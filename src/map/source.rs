//! Resolve map names and paths through loose files and the retained asset VFS.
//!
//! Owns source selection and the identity of the exact bytes consumed by the
//! parser. Frontend discovery and tools use the same resolution path.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::panic))]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::assets::asset_manager::{AssetManager, ResolvedAssetFile};
use crate::assets::error::AssetError;
use crate::map::map_file::{self, MapFile};
use crate::rules::ini_parser::IniFile;
use crate::util::sha256::sha256_hex;

const MMX_EXTENSION: &str = "mmx";
const YRO_EXTENSION: &str = "yro";
const MAP_EXTENSION: &str = "map";
const MPR_EXTENSION: &str = "mpr";
const YRM_EXTENSION: &str = "yrm";

const MAP_EXTENSIONS: [&str; 5] = [
    MMX_EXTENSION,
    YRO_EXTENSION,
    MAP_EXTENSION,
    MPR_EXTENSION,
    YRM_EXTENSION,
];
pub(super) const CUSTOM_MAP_EXTENSIONS: &[&str] = &[MAP_EXTENSION, YRM_EXTENSION, MPR_EXTENSION];
pub(super) const INSTALLED_MULTIPLAYER_MAP_EXTENSIONS: &[&str] = &[YRM_EXTENSION, MPR_EXTENSION];
pub(super) const LOOSE_YRO_EXTENSIONS: &[&str] = &[YRO_EXTENSION];
pub const MAX_TRANSFER_MAP_BYTES: usize = 8 * 1024 * 1024;
pub mod cache;
pub use cache::OfficialRulesetCache;
mod saved_path;
pub use cache::CacheLease;

/// The built-in Ice Lake scenario is the last fallback after files and archives.
pub(super) const ICE_LAKE: &str = "vera-ice-lake.map";

pub fn bundled_map_bytes(name: &str) -> Option<&'static [u8]> {
    name.eq_ignore_ascii_case(ICE_LAKE)
        .then_some(include_bytes!("bundled/vera-ice-lake.map").as_slice())
}

/// Exact source whose bytes were parsed into the active map.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoadedMapSource {
    Loose {
        #[serde(flatten, with = "saved_path")]
        path: PathBuf,
        payload_len: usize,
        /// Hash of the consumed file buffer, including the wrapper for .mmx.
        source_sha256: String,
        /// Retain an installed download until the last active consumer drops it.
        #[serde(skip)]
        cache_lease: CacheLease,
    },
    Mix {
        logical_name: String,
        source_archive: String,
        entry_id: i32,
        payload_len: usize,
        /// Hash of the extracted entry bytes passed to the map INI parser.
        source_sha256: String,
    },
    Bundled {
        logical_name: String,
        payload_len: usize,
        source_sha256: String,
    },
    Generated {
        seed_name: String,
        /// Actual seed-file input to generation. Older or missing-file sources
        /// retain `None`; their constructor-default gameplay remains valid.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed_source: Option<GeneratedSeedSource>,
    },
    LegacyFallback {
        label: String,
    },
}

impl LoadedMapSource {
    /// Lookup name and external mission directory after restoring a saved world.
    /// A moved install can find its own copy by basename. Its old parent no
    /// longer supplies the directory for the next mission.
    ///
    /// VERA: a saved game is a file from a stranger, so its path is asked about
    /// only inside a map folder ([`saved_map_folder`]). Any other path, such as
    /// a network share or a device, is never touched and counts as moved. Under
    /// `launch_dir` the next mission is looked for there, as the launch did.
    pub fn restored_loose_lookup<'a>(
        &'a self,
        ra2_dir: Option<&'a Path>,
        launch_dir: Option<&'a Path>,
    ) -> (Option<&'a str>, Option<&'a Path>) {
        let Self::Loose { path, .. } = self else {
            return (None, None);
        };
        let folder = saved_map_folder(ra2_dir, launch_dir, path);
        if folder.is_some() && crate::util::file_system::is_file(path) {
            return (
                path.to_str().or_else(|| saved_path::basename(path)),
                if folder == launch_dir {
                    launch_dir
                } else {
                    path.parent().filter(|dir| !dir.as_os_str().is_empty())
                },
            );
        }
        (saved_path::basename(path), None)
    }

    /// Keep an external file and its continuation directory. A moved loose
    /// mission may use the selected package's copy if its saved bytes match.
    pub fn restored_campaign_lookup<'a>(
        &'a self,
        ra2_dir: Option<&'a Path>,
        launch_dir: Option<&'a Path>,
        assets: Option<&'a AssetManager>,
        scenario: &'a str,
    ) -> Option<(Option<&'a str>, Option<&'a Path>)> {
        let original = self.restored_loose_lookup(ra2_dir, launch_dir);
        let Self::Loose {
            path, payload_len, ..
        } = self
        else {
            return Some(original);
        };
        let Some(assets) = assets else {
            return Some(original);
        };
        let Some(row) = assets
            .client_install()
            .and_then(|c| c.loose_campaign(scenario))
        else {
            return Some(original);
        };
        let Some(target) = assets.mod_dir().and_then(|root| row.loose_path(root).ok()) else {
            return Some(original);
        };
        if *path != target {
            if original.1.is_some() {
                return Some(original);
            }
            // A different file of the same name cannot restart this saved mission.
            let source = read_loose_map_input_bounded(&target, Some(*payload_len))
                .ok()?
                .source;
            if source.physical_identity() != self.physical_identity() {
                return None;
            }
        }
        Some((Some(&row.scenario), None))
    }

    /// Fixed authored map bytes, as opposed to a seed or a legacy fallback.
    pub fn is_authored(&self) -> bool {
        matches!(
            self,
            Self::Loose { .. } | Self::Mix { .. } | Self::Bundled { .. }
        )
    }

    pub fn physical_identity(&self) -> Option<(usize, &str)> {
        match self {
            Self::Loose {
                payload_len,
                source_sha256,
                ..
            }
            | Self::Mix {
                payload_len,
                source_sha256,
                ..
            }
            | Self::Bundled {
                payload_len,
                source_sha256,
                ..
            } => Some((*payload_len, source_sha256)),
            Self::Generated {
                seed_source: Some(seed),
                ..
            } => Some((seed.payload_len, &seed.source_sha256)),
            _ => None,
        }
    }
}

pub use crate::util::transfer_digest::valid_source_sha256;

/// The scenario's name for a map a launch resolved to a rooted path beside its
/// launch file (`-SPAWN`). That path names a temporary directory, and the name
/// is hashed state: recording and playback must agree wherever the map lives.
/// `has_root`, since `is_absolute` rejects the browser's `/spawn/...` paths.
pub fn portable_map_name(name: &str) -> &str {
    let path = Path::new(name);
    if path.has_root() {
        path.file_name()
            .and_then(|file| file.to_str())
            .unwrap_or(name)
    } else {
        name
    }
}

/// A logical file name: one that stays inside the folder it is joined to and
/// names a file there. No drive, root, `.` or `..` part and no Windows device,
/// under both separator spellings whatever OS runs the game, so a name from a
/// peer, a map, a mod or a saved game is admitted alike everywhere and can
/// never name a host path, a network share or a device.
pub fn is_logical_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.chars().any(char::is_control)
        && !name.contains(':')
        && name.split(['/', '\\']).all(|part| {
            !part.is_empty() && part != "." && part != ".." && !is_windows_device_name(part)
        })
}

/// Whether Windows reads `part` as a device in whatever folder it is, as it
/// does up to Windows 10: `CON`, `CONIN$`, `CONOUT$`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9` and
/// `LPT0`-`LPT9` (also with a superscript 1-3), with any extension. Opening
/// such a name reads or writes the device, not a file
/// (Microsoft, "Naming Files, Paths, and Namespaces").
fn is_windows_device_name(part: &str) -> bool {
    let device = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end()
        .to_ascii_uppercase();
    let mut rest = device.chars().skip(3);
    matches!(
        device.as_str(),
        "CON" | "CONIN$" | "CONOUT$" | "PRN" | "AUX" | "NUL"
    ) || ((device.starts_with("COM") || device.starts_with("LPT"))
        && matches!(
            rest.next(),
            Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}')
        )
        && rest.next().is_none())
}

/// A multiplayer map name is a VFS-relative logical identity, never a peer's
/// host path, with the same admission on every client. Absolute cache paths
/// remain internal `LoadedMapSource` values and do not pass this boundary.
pub fn validate_network_map_name(name: &str) -> Result<()> {
    anyhow::ensure!(
        is_logical_name(name),
        "invalid logical multiplayer map name"
    );
    Ok(())
}

/// The map folder that holds a loose map path a saved game recorded, or `None`
/// when the path may not be opened again. A save is a file from a stranger, so
/// its path counts only inside a folder this game already reads maps from:
/// `launch_dir`, the folder an external launch named, or [`local_map_path`]'s.
/// Any other path, such as a network share or a device, is never touched: the
/// test reads the path's text only, because asking the file system about a
/// share already contacts it.
fn saved_map_folder<'a>(
    ra2_dir: Option<&'a Path>,
    launch_dir: Option<&'a Path>,
    path: &Path,
) -> Option<&'a Path> {
    let roots = launch_dir
        .into_iter()
        .chain(mod_dir())
        .chain(ra2_dir)
        .chain(downloaded_maps_dir());
    saved_map_folder_in(roots, path)
}

/// A folder counts only with a name of its own: an unset one, or a drive or
/// file-system root, would hold every path.
fn saved_map_folder_in<'a>(
    roots: impl IntoIterator<Item = &'a Path>,
    path: &Path,
) -> Option<&'a Path> {
    use std::path::Component;
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    roots.into_iter().find(|root| {
        root.components()
            .any(|part| matches!(part, Component::Normal(_)))
            && path != *root
            && path.starts_with(root)
    })
}

/// Identity of the seed bytes consumed by the normal generated-map loader.
/// These bytes describe generation inputs, not the emitted map's INI bytes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GeneratedSeedSource {
    pub path: PathBuf,
    pub payload_len: usize,
    pub source_sha256: String,
}

impl GeneratedSeedSource {
    pub fn from_consumed_bytes(path: PathBuf, bytes: &[u8]) -> Self {
        Self {
            path,
            payload_len: bytes.len(),
            source_sha256: sha256_hex(bytes),
        }
    }
}

/// Parsed map paired with the exact source consumed by the parser.
pub struct LoadedMap {
    pub map: MapFile,
    pub source: LoadedMapSource,
}

pub fn read_map_ini_for_metadata(path: &Path) -> Option<IniFile> {
    map_file::ini_from_file_bytes(crate::util::file_system::read(path).ok()?.into()).ok()
}

/// The selected loose map's INI with gameplay's directive resolution. Terrain
/// and other packed sections stay encoded while the chooser reads its header.
pub(super) fn read_effective_loose_map_ini(path: &Path, assets: &AssetManager) -> Option<IniFile> {
    let ini = read_map_ini_for_metadata(path)?;
    expand_map_ini_with_options(ini, &path.to_string_lossy(), assets, false).ok()
}

/// Physical INI plus the exact source bytes used by shell map verification.
/// Unlike full MapFile parsing, native6951F0 admits an INI without requiring
/// a playable map header before comparing its [Digest] text.
pub struct LoadedMapIni {
    pub ini: IniFile,
    pub source: LoadedMapSource,
}

struct MapInput<'a> {
    bytes: Cow<'a, [u8]>,
    source: LoadedMapSource,
}

impl<'a> MapInput<'a> {
    fn loose(path: &Path, bytes: Cow<'a, [u8]>) -> Self {
        let source = LoadedMapSource::Loose {
            cache_lease: Default::default(),
            path: path.to_path_buf(),
            payload_len: bytes.len(),
            source_sha256: sha256_hex(&bytes),
        };
        Self { bytes, source }
    }

    fn from_asset(logical_name: String, file: ResolvedAssetFile<'a>) -> Self {
        match file {
            ResolvedAssetFile::Loose { path, entry } => {
                Self::loose(path, Cow::Borrowed(entry.bytes))
            }
            ResolvedAssetFile::Mix(entry) => Self {
                bytes: Cow::Borrowed(entry.bytes),
                source: LoadedMapSource::Mix {
                    logical_name,
                    source_archive: entry.source_archive.to_owned(),
                    entry_id: entry.entry_id,
                    payload_len: entry.bytes.len(),
                    source_sha256: sha256_hex(entry.bytes),
                },
            },
        }
    }

    /// The browser build's [`Self::from_asset`], for a file resolved
    /// without its archive keeping it: the same bytes and source.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn from_unkept(
        logical_name: String,
        file: crate::assets::asset_manager::UnkeptAssetFile<'a>,
    ) -> Self {
        use crate::assets::asset_manager::UnkeptAssetFile;
        match file {
            UnkeptAssetFile::Loose(file) => Self::from_asset(logical_name, file),
            UnkeptAssetFile::Mix {
                bytes,
                source_archive,
                entry_id,
            } => Self {
                source: LoadedMapSource::Mix {
                    logical_name,
                    source_archive: source_archive.to_owned(),
                    entry_id,
                    payload_len: bytes.len(),
                    source_sha256: sha256_hex(&bytes),
                },
                bytes: Cow::Owned(bytes.to_vec()),
            },
        }
    }
}

static DOWNLOADED_MAPS_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// VERA's folder for maps it downloads or receives (`PathsConfig::
/// downloaded_maps_dir`), set once at start. Map lookups and Choose Map's
/// scan read it after the game folder; without it only the game folder counts.
/// It also holds the random-map dialog's files ([`random_map_dir`]).
pub fn set_downloaded_maps_dir(dir: PathBuf) {
    let _ = DOWNLOADED_MAPS_DIR.set(dir);
}

pub fn downloaded_maps_dir() -> Option<&'static Path> {
    DOWNLOADED_MAPS_DIR.get().map(PathBuf::as_path)
}

static MOD_DIR: std::sync::RwLock<Option<&'static Path>> = std::sync::RwLock::new(None);

/// VERA: the mod folder in use (`app::mods`), set at each start. Its maps
/// read as if they had been copied on top of the game folder: a lookup finds
/// a mod's file first, and Choose Map's scan lists it in place of a
/// game-folder file of the same name. A desktop run starts once; the browser
/// build starts again in one page, perhaps with another mod or none, so each
/// start sets it anew. The path is leaked to hand out `&'static`: a few bytes
/// a start.
pub fn set_mod_dir(dir: Option<PathBuf>) {
    let dir = dir.map(|dir| &*Box::leak(dir.into_boxed_path()));
    *MOD_DIR
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

pub fn mod_dir() -> Option<&'static Path> {
    *MOD_DIR
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The folders a listing of the game folder reads, for
/// `case_insensitive_path::native_listing_over`: `ra2_dir`, then the mod's.
pub fn game_folders(ra2_dir: &Path) -> Vec<&Path> {
    game_folders_in(ra2_dir, mod_dir())
}

pub(crate) fn game_folders_in<'a>(
    ra2_dir: &'a Path,
    selected_mod: Option<&'a Path>,
) -> Vec<&'a Path> {
    std::iter::once(ra2_dir).chain(selected_mod).collect()
}

/// The file `name` of the game folder: the mod's when it has one.
pub fn game_folder_file(ra2_dir: &Path, name: &str) -> PathBuf {
    game_folder_file_in(ra2_dir, mod_dir(), name)
}

pub(crate) fn game_folder_file_in(
    ra2_dir: &Path,
    selected_mod: Option<&Path>,
    name: &str,
) -> PathBuf {
    selected_mod
        .into_iter()
        .chain(std::iter::once(ra2_dir))
        .find_map(|root| existing_map_file(root.join(name)))
        .unwrap_or_else(|| ra2_dir.join(name))
}

/// Preserve an explicit spelling, then use the same case-insensitive basename
/// lookup as the asset provider before trying a lower-priority root.
fn existing_map_file(path: PathBuf) -> Option<PathBuf> {
    if crate::util::file_system::exists(&path) {
        return Some(path);
    }
    crate::util::case_insensitive_path::find(path.parent()?, path.file_name()?.to_str()?)
}

/// Where the random-map dialog's files live: `RandMap.Sed`, its `RandMap.img`
/// preview and the Random Maps subfolder for saved seeds. gamemd keeps them in its own folder
/// (`RandomMapSetupDialog__Run` 0x00595BC0 writes `RandMap.img`, its accepted
/// caller 0x005E8590 `RandMap.Sed`); VERA never writes the game folder, so
/// they are in its Maps folder. Without that folder (tests and tools), `root`.
pub fn random_map_dir(root: &Path) -> &Path {
    downloaded_maps_dir().unwrap_or(root)
}

/// A map file by name: the mod folder in use, then the game folder, then
/// VERA's downloaded maps. A seed is only looked for in [`random_map_dir`].
pub fn local_map_path(ra2_dir: &Path, map_name: &str) -> Result<PathBuf> {
    local_map_path_in(mod_dir(), ra2_dir, downloaded_maps_dir(), map_name)
}

/// Locate an installed authored scenario by its recorded bytes. A mod can
/// shadow a name without shadowing the manifest that supplied its recording.
pub fn matching_loose_map_path(
    ra2_dir: &Path,
    selected_mod: Option<&Path>,
    logical_name: &str,
    expected_sha256: &str,
) -> Option<PathBuf> {
    if !is_logical_name(logical_name) || !valid_source_sha256(expected_sha256) {
        return None;
    }
    game_folders_in(ra2_dir, selected_mod)
        .into_iter()
        .rev()
        .filter_map(|root| existing_map_file(root.join(logical_name)))
        .find(|path| {
            read_loose_map_input_bounded(path, Some(MAX_TRANSFER_MAP_BYTES))
                .ok()
                .and_then(|input| {
                    input
                        .source
                        .physical_identity()
                        .map(|(_, digest)| digest == expected_sha256)
                })
                .unwrap_or(false)
        })
}

fn local_map_path_in(
    mod_dir: Option<&Path>,
    ra2_dir: &Path,
    downloaded: Option<&Path>,
    map_name: &str,
) -> Result<PathBuf> {
    let direct = PathBuf::from(map_name);
    if direct.is_absolute() && crate::util::file_system::exists(&direct) {
        return Ok(direct);
    }
    // An older `RandMap.Sed` in the game folder is not the dialog's.
    let seed = crate::map::rmg::is_seed_selection(map_name);
    let first = if seed {
        downloaded.unwrap_or(ra2_dir)
    } else {
        ra2_dir
    };
    let roots = mod_dir
        .filter(|_| !seed)
        .into_iter()
        .chain(std::iter::once(first))
        .chain(downloaded.filter(|_| !seed));
    for root in roots {
        if let Some(exact) = existing_map_file(root.join(map_name)) {
            return Ok(exact);
        }
        for ext in MAP_EXTENSIONS {
            if let Some(candidate) = existing_map_file(root.join(format!("{map_name}.{ext}"))) {
                return Ok(candidate);
            }
        }
    }
    Err(anyhow::anyhow!(
        "Map '{}' not found (checked the retail root and .mmx/.yro/.map/.mpr/.yrm variants)",
        map_name
    ))
}

fn read_loose_map_input(path: &Path) -> Result<MapInput<'static>> {
    read_loose_map_input_bounded(path, None)
}

fn read_loose_map_input_bounded(path: &Path, limit: Option<usize>) -> Result<MapInput<'static>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let bytes = {
        use std::io::Read;
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path)?;
        file.take(limit.map_or(u64::MAX, |limit| (limit as u64).saturating_add(1)))
            .read_to_end(&mut bytes)?;
        bytes
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let bytes = crate::util::file_system::read_admitted(path, |len| -> Result<()> {
        anyhow::ensure!(
            limit.is_none_or(|limit| len <= limit as u64),
            "map exceeds transfer size limit"
        );
        Ok(())
    })?;
    anyhow::ensure!(
        limit.is_none_or(|limit| bytes.len() <= limit),
        "map exceeds transfer size limit"
    );
    Ok(MapInput::loose(path, Cow::Owned(bytes)))
}

fn decode_map(input: MapInput<'_>) -> Result<LoadedMap> {
    let map = if matches!(input.source, LoadedMapSource::Loose { .. }) {
        map_file::load_from_bytes(input.bytes.into_owned())?
    } else {
        MapFile::from_bytes(&input.bytes)?
    };
    Ok(LoadedMap {
        map,
        source: input.source,
    })
}

fn decode_metadata(input: MapInput<'_>) -> Result<LoadedMapIni> {
    // An encrypted map that does not open (no decoder, no key) is refused, not
    // read as the empty map below.
    let bytes = map_file::decrypted(input.bytes)?;
    Ok(LoadedMapIni {
        //695349 ignores INI.Load's boolean before ReadString. A malformed
        // physical file still supplies the reader default; it must not cause
        // a fallback to a different MIX payload.
        ini: map_file::ini_from_file_bytes(bytes).unwrap_or_else(|_| IniFile::empty()),
        source: input.source,
    })
}

fn expand_map_ini(
    ini: IniFile,
    source: &LoadedMapSource,
    assets: &AssetManager,
) -> Result<IniFile> {
    let name = match source {
        LoadedMapSource::Loose { path, .. } => path.to_string_lossy(),
        LoadedMapSource::Mix { logical_name, .. }
        | LoadedMapSource::Bundled { logical_name, .. } => Cow::Borrowed(logical_name.as_str()),
        _ => Cow::Borrowed("<map>"),
    };
    expand_map_ini_with_options(ini, &name, assets, false)
}

fn expand_map_ini_with_options(
    ini: IniFile,
    name: &str,
    assets: &AssetManager,
    strict: bool,
) -> Result<IniFile> {
    // A map expands the same directives every other INI does: Ares'
    // `[#include]` in a game read the Ares way, Phobos' `[$Include]` and
    // `$Inherits` from its own data in every build. A map with neither leaves
    // the traversal on its first scan.
    let (expanded, _) = crate::rules::retail_sources::expand_ini_with_assets(
        assets,
        ini,
        name,
        crate::rules::ini_parser::directives::DirectiveOptions {
            strict,
            ..crate::rules::ini_parser::directives::DirectiveOptions::production()
        },
    )
    .map_err(anyhow::Error::msg)?;
    Ok(expanded.ini)
}

/// Network admission uses the exact ordinary expansion owner, but a missing or
/// cyclic dependency cannot silently become a different multiplayer map.
pub fn resolve_network_map_ini(
    mut loaded: LoadedMapIni,
    assets: &AssetManager,
    seed: bool,
    logical_name: &str,
) -> Result<LoadedMapIni> {
    if !seed {
        loaded.ini = expand_map_ini_with_options(loaded.ini, logical_name, assets, true)?;
    }
    Ok(loaded)
}

/// Run the ordinary map parser only after its shared include expansion. A
/// downloaded include root can legitimately obtain its Map/pack sections from
/// the local dependency closure, but that closure must make a playable map.
pub fn validate_network_map_content(ini: &IniFile, seed: bool) -> Result<()> {
    if !seed {
        MapFile::from_ini(ini.clone())?;
    }
    Ok(())
}

/// `ares`: Ares.dll is loaded (the game is read the Ares way); only a seed
/// reads it, whose bytes then carry the Urban Areas box
/// (`RmgOptions::to_sed_bytes`).
pub fn effective_network_map_digest(ini: &IniFile, seed: bool, ares: bool) -> String {
    if seed {
        let mut options = crate::map::rmg::RmgOptions::default();
        options.apply_sed(ini, ares);
        options.normalize();
        return IniFile::from_bytes(&options.to_sed_bytes(ares))
            .expect("serialized seed INI")
            .multiplayer_digest();
    }
    let mut checked = ini.clone();
    checked.remove_digest_for_checked_load();
    checked.multiplayer_digest()
}

pub fn load_network_map_ini(
    root: &Path,
    name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapIni> {
    // Select the physical winner before checking its dependency closure. An
    // absent include must not turn a loose winner into a different MIX map.
    let loaded = load_map_input_with_assets(
        root,
        name,
        assets,
        Some(MAX_TRANSFER_MAP_BYTES),
        decode_metadata,
    )?;
    resolve_network_map_ini(
        loaded,
        assets,
        crate::map::rmg::is_seed_selection(name),
        name,
    )
}

fn decode_map_with_assets(input: MapInput<'_>, assets: &AssetManager) -> Result<LoadedMap> {
    let ini = if matches!(input.source, LoadedMapSource::Loose { .. }) {
        map_file::ini_from_file_bytes(input.bytes)?
    } else {
        IniFile::from_bytes(&input.bytes)?
    };
    let ini = expand_map_ini(ini, &input.source, assets)?;
    Ok(LoadedMap {
        map: MapFile::from_ini(ini)?,
        source: input.source,
    })
}

fn decode_metadata_with_assets(input: MapInput<'_>, assets: &AssetManager) -> Result<LoadedMapIni> {
    let mut loaded = decode_metadata(input)?;
    loaded.ini = expand_map_ini(loaded.ini, &loaded.source, assets)?;
    Ok(loaded)
}

/// Both gameplay and shell metadata use this one loose-before-MIX resolution
/// policy and the supplied provider's mod choice, not another process-global
/// selection. Preserve the existing fallback on a failed loose parse.
fn load_map_input_with_assets<T>(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
    limit: Option<usize>,
    decode: impl Fn(MapInput<'_>) -> Result<T>,
) -> Result<T> {
    if let Some(root) = assets.mod_dir()
        && let Some(client) = assets.client_install()
    {
        // A launcher-admitted loose mission remains that file, even when a
        // lower-priority archive contains a valid scenario of the same name.
        let requested = Path::new(map_name);
        let relative = requested.strip_prefix(root).unwrap_or(requested);
        if let Some(row) = relative
            .to_str()
            .and_then(|name| client.loose_campaign(name))
        {
            let path = row.loose_path(root).map_err(anyhow::Error::msg)?;
            return decode(read_loose_map_input_bounded(&path, limit)?);
        }
    }
    let local = local_map_path_in(assets.mod_dir(), ra2_dir, downloaded_maps_dir(), map_name)
        .and_then(|path| read_loose_map_input_bounded(&path, limit))
        .and_then(&decode);
    match local {
        Ok(value) => Ok(value),
        Err(local_err) => {
            let candidates = asset_map_candidates(map_name);
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            for candidate in &candidates {
                let file = assets
                    .resolve_file_with_limit(candidate, limit)
                    .map_err(|error| match error {
                        AssetError::ReadLimitExceeded { .. } => {
                            anyhow::anyhow!("map exceeds transfer size limit")
                        }
                        error => error.into(),
                    })?;
                if let Some(file) = file {
                    return decode(MapInput::from_asset(candidate.to_owned(), file));
                }
            }
            // The browser build's archives do not keep a map read here: each
            // read is one decode (a Choose Map row, a match's load), and the
            // retail archives hold hundreds of maps.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            for candidate in &candidates {
                let file = assets
                    .resolve_file_unkept_with_limit(candidate, limit)
                    .map_err(|error| match error {
                        AssetError::ReadLimitExceeded { .. } => {
                            anyhow::anyhow!("map exceeds transfer size limit")
                        }
                        error => error.into(),
                    })?;
                if let Some(file) = file {
                    return decode(MapInput::from_unkept(candidate.to_owned(), file));
                }
            }
            if let Some((name, bytes)) = candidates
                .iter()
                .find_map(|name| bundled_map_bytes(name).map(|bytes| (name, bytes)))
            {
                anyhow::ensure!(
                    limit.is_none_or(|max| bytes.len() <= max),
                    "map exceeds transfer size limit"
                );
                return decode(MapInput {
                    bytes: Cow::Borrowed(bytes),
                    source: LoadedMapSource::Bundled {
                        logical_name: name.to_owned(),
                        payload_len: bytes.len(),
                        source_sha256: sha256_hex(bytes),
                    },
                });
            }
            Err(local_err)
        }
    }
}

pub fn load_map_by_name_or_path_with_assets(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMap> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| {
        decode_map_with_assets(input, assets)
    })
}

/// The file a game of `map_name` would load, chosen as metadata and gameplay
/// choose it (loose before MIX) but not parsed: its source, whose
/// `physical_identity` is the file's length and SHA-256.
pub fn map_source_identity(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapSource> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| Ok(input.source))
}

/// The INI of the map a restored save was played on, read again for what
/// the save does not carry: the client modules' `ui.wasm`, `[VeraUI]` and
/// storage key (RFC 0001 section 10). The file is found as the restored
/// world finds it ([`LoadedMapSource::restored_loose_lookup`], then the
/// ordinary loose-before-MIX lookup), and counts only when its length and
/// SHA-256 are the saved ones. `Ok(None)` for a source without authored
/// bytes (a generated map, a fallback), which embeds nothing.
pub fn reread_saved_map_ini(
    source: &LoadedMapSource,
    ra2_dir: &Path,
    launch_dir: Option<&Path>,
    assets: &AssetManager,
) -> Result<Option<IniFile>> {
    let Some((length, digest)) = source.physical_identity().filter(|_| source.is_authored()) else {
        return Ok(None);
    };
    let name = match source {
        LoadedMapSource::Loose { .. } => source
            .restored_loose_lookup(Some(ra2_dir), launch_dir)
            .0
            .ok_or_else(|| anyhow::anyhow!("the saved map path has no file name"))?,
        LoadedMapSource::Mix { logical_name, .. }
        | LoadedMapSource::Bundled { logical_name, .. } => logical_name.as_str(),
        _ => return Ok(None),
    };
    load_map_input_with_assets(ra2_dir, name, assets, None, |input| {
        anyhow::ensure!(
            input.source.physical_identity() == Some((length, digest)),
            "the map file {name} is not the one the game was saved on"
        );
        decode_metadata_with_assets(input, assets)
    })
    .map(|loaded| Some(loaded.ini))
}

pub fn load_map_ini_by_name_or_path_with_assets(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapIni> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| {
        decode_metadata_with_assets(input, assets)
    })
}

/// Read upload bytes through the same loose-before-MIX source selection as
/// metadata and gameplay, with a hard allocation bound.
pub enum TransferMapSource {
    Loose {
        path: PathBuf,
        cache_lease: CacheLease,
    },
    Memory(Vec<u8>),
}

pub fn prepare_transfer_map_source(
    source: &LoadedMapSource,
    assets: &AssetManager,
) -> Result<TransferMapSource> {
    match source {
        LoadedMapSource::Loose {
            path, cache_lease, ..
        } => Ok(TransferMapSource::Loose {
            path: path.clone(),
            cache_lease: cache_lease.clone(),
        }),
        LoadedMapSource::Mix { logical_name, .. } => {
            let resolved = assets
                .resolve_ref_bounded(logical_name, MAX_TRANSFER_MAP_BYTES)?
                .ok_or_else(|| anyhow::anyhow!("selected map source disappeared"))?;
            // A MIX entry is already plaintext. Only a loose file has its own sealed
            // representation that can be sent without disclosing the map.
            anyhow::ensure!(
                !assets.from_encrypted_file(logical_name),
                "a map inside an encrypted archive cannot be transferred"
            );
            Ok(TransferMapSource::Memory(resolved.bytes.to_vec()))
        }
        LoadedMapSource::Bundled { logical_name, .. } => {
            let bytes = bundled_map_bytes(logical_name)
                .ok_or_else(|| anyhow::anyhow!("selected bundled map is unavailable"))?;
            Ok(TransferMapSource::Memory(bytes.to_vec()))
        }
        _ => anyhow::bail!("selected map has no transferable file"),
    }
}

/// The bytes of the loaded map, as a recording stores them.
pub fn map_bytes(source: &LoadedMapSource, assets: &AssetManager) -> Result<Vec<u8>> {
    match prepare_transfer_map_source(source, assets)? {
        TransferMapSource::Loose { path, .. } => Ok(crate::util::file_system::read(path)?),
        TransferMapSource::Memory(bytes) => Ok(bytes),
    }
}

pub fn transfer_file_source(path: &Path, resource: TransferResource) -> Result<LoadedMapSource> {
    let input = read_loose_map_input_bounded(path, Some(resource.limit()))?;
    decode_transfer(&input.bytes, resource)?;
    Ok(input.source)
}

impl TransferMapSource {
    pub fn read(self, expected_digest: &str, expected_length: usize) -> Result<Vec<u8>> {
        let bytes = match self {
            Self::Loose { path, cache_lease } => {
                let input = read_loose_map_input_bounded(
                    &path,
                    Some(expected_length.min(MAX_TRANSFER_MAP_BYTES)),
                )?;
                drop(cache_lease);
                input.bytes.into_owned()
            }
            Self::Memory(bytes) => bytes,
        };
        anyhow::ensure!(
            bytes.len() == expected_length
                && bytes.len() <= MAX_TRANSFER_MAP_BYTES
                && sha256_hex(&bytes) == expected_digest,
            "map bytes changed before upload"
        );
        Ok(bytes)
    }
}

/// Which normal loader consumes the received physical bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferResource {
    Map,
    Seed,
    Preview,
    Rules,
}
impl TransferResource {
    pub fn limit(self) -> usize {
        match self {
            Self::Preview => 512 * 1024,
            Self::Rules => crate::rules::room_inis::MAX_ROOM_INI_BYTES,
            Self::Map | Self::Seed => MAX_TRANSFER_MAP_BYTES,
        }
    }
    fn extension(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Seed => "sed",
            Self::Preview => "pcx",
            Self::Rules => "vri",
        }
    }
}

pub enum TransferContent {
    Scenario(IniFile),
    Preview(crate::map::preview::DecodedPreview),
}
pub struct LoadedTransferAsset {
    pub source: LoadedMapSource,
    pub content: TransferContent,
}

/// Whether this build's gameplay selection will expand includes after the
/// transfer is installed, as the directive owner selects them.
fn include_expansion_will_run(ini: &IniFile) -> bool {
    crate::rules::ini_parser::directives::DirectiveOptions::production().expands_includes(ini)
}

fn decode_transfer(bytes: &[u8], resource: TransferResource) -> Result<TransferContent> {
    anyhow::ensure!(
        resource != TransferResource::Rules,
        "room rules are installed in memory"
    );
    if resource == TransferResource::Preview {
        anyhow::ensure!(bytes.len() >= 128, "preview header missing");
        let width = u16::from_le_bytes([bytes[8], bytes[9]])
            .checked_sub(u16::from_le_bytes([bytes[4], bytes[5]]))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| anyhow::anyhow!("invalid preview bounds"))?;
        let height = u16::from_le_bytes([bytes[10], bytes[11]])
            .checked_sub(u16::from_le_bytes([bytes[6], bytes[7]]))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| anyhow::anyhow!("invalid preview bounds"))?;
        // Transferred PCX and packed-map previews share the safe edge limit;
        // the network resource retains its stricter total-pixel allowance.
        let pixels =
            crate::map::preview::expected_preview_pixels(u32::from(width), u32::from(height))?;
        anyhow::ensure!(pixels <= 2 * 1024 * 1024, "preview dimensions exceed limit");
        let scan = usize::from(u16::from_le_bytes([bytes[66], bytes[67]]))
            .checked_mul(usize::from(bytes[65]))
            .and_then(|n| n.checked_mul(usize::from(height)));
        anyhow::ensure!(
            scan.is_some_and(|n| n <= 8 * 1024 * 1024),
            "preview dimensions exceed limit"
        );
        let image = crate::assets::pcx_file::PcxFile::from_transfer_bytes(bytes)?;
        return Ok(TransferContent::Preview(
            crate::map::preview::DecodedPreview {
                width: u32::from(image.width),
                height: u32::from(image.height),
                rgba: image.to_rgba(None),
            },
        ));
    }
    let ini = map_file::ini_from_transfer_bytes(bytes.to_vec(), resource == TransferResource::Map)?;
    if resource == TransferResource::Seed {
        anyhow::ensure!(
            ini.section("RandomMap").is_some(),
            "random-map seed options missing"
        );
        let mut options = crate::map::rmg::RmgOptions::default();
        // The options are read and dropped: whether Ares.dll is loaded (the
        // Urban Areas box) changes nothing here.
        options.apply_sed(&ini, false);
        options.normalize();
    } else if !include_expansion_will_run(&ini) {
        map_file::MapFile::from_ini(ini.clone())?;
    }
    Ok(TransferContent::Scenario(ini))
}

/// Exact bytes are verified before any publication. Only locally generated
/// names are written; failed validation/writes leave no published partial file.
pub fn install_received_asset(
    directory: &Path,
    bytes: Vec<u8>,
    digest: &str,
    length: usize,
    resource: TransferResource,
) -> Result<LoadedTransferAsset> {
    install_received_asset_with_limits(
        directory,
        bytes,
        digest,
        length,
        resource,
        cache::Limits::default(),
    )
}

fn install_received_asset_with_limits(
    directory: &Path,
    bytes: Vec<u8>,
    digest: &str,
    length: usize,
    resource: TransferResource,
    limits: cache::Limits,
) -> Result<LoadedTransferAsset> {
    anyhow::ensure!(valid_source_sha256(digest), "invalid map source identity");
    anyhow::ensure!(
        length > 0 && length <= resource.limit() && bytes.len() == length,
        "invalid received map length"
    );
    anyhow::ensure!(
        sha256_hex(&bytes) == digest,
        "received map checksum differs"
    );
    let content = decode_transfer(&bytes, resource)?;
    let cache = cache::Cache::open(directory, true, limits)?;
    let path = cache.path(digest, resource)?;
    let already_cached = read_loose_map_input_bounded(&path, Some(resource.limit()))
        .is_ok_and(|previous| previous.bytes.as_ref() == bytes.as_slice());
    if already_cached {
        cache.make_room(&path, 0)?;
    } else {
        cache.publish(&path, &bytes)?;
    }
    let source = LoadedMapSource::Loose {
        cache_lease: cache.pin(&path)?,
        path,
        payload_len: length,
        source_sha256: digest.to_owned(),
    };
    Ok(LoadedTransferAsset { source, content })
}

/// The name a received or downloaded map is kept under in VERA's Maps folder: the
/// last part of `host_file` with `.map` for its extension. Refused when that
/// would be hidden (a leading dot) or hold a character Windows forbids in file
/// names; a name Windows reserves is no logical name ([`is_logical_name`]). A
/// name that passes is one every platform can save.
pub fn kept_map_file_name(host_file: &str) -> Result<String> {
    validate_network_map_name(host_file)?;
    let stem = host_file
        .rsplit(['/', '\\'])
        .next()
        .and_then(|name| Path::new(name).file_stem())
        .and_then(|stem| stem.to_str())
        .filter(|stem| {
            !stem.is_empty()
                && !stem.starts_with('.')
                && !stem.ends_with([' ', '.'])
                && !stem.contains(['<', '>', '"', '|', '?', '*'])
        })
        .ok_or_else(|| anyhow::anyhow!("received map has no file name"))?;
    Ok(format!("{stem}.map"))
}

/// Pack files follow the existing top-level rows. Walk only inside the
/// player's Maps directory, using the same relative name for discovery,
/// lookup and reuse of identical downloads on every platform.
pub(super) fn nested_map_entries(entries: &[PathBuf], higher: &[&Path]) -> Vec<(PathBuf, String)> {
    use crate::util::case_insensitive_path::native_listing;
    let mut files = Vec::new();
    let mut pending = std::collections::VecDeque::new();
    for path in entries {
        if let Some((name, true)) = pack_member(path, "") {
            pending.push_back((path.clone(), name));
        }
    }
    while let Some((dir, prefix)) = pending.pop_front() {
        let paths = match native_listing(&dir) {
            Ok(paths) => paths,
            Err(error) => {
                log::warn!("Could not list {}: {error}", dir.display());
                continue;
            }
        };
        let Some(shadowed) = pack_overrides(higher, &prefix) else {
            continue;
        };
        for path in paths {
            let Some((name, directory)) = pack_member(&path, &prefix) else {
                continue;
            };
            if directory {
                pending.push_back((path, name));
            } else if is_custom_map_name(&path) && !shadowed.contains(&name.to_ascii_lowercase()) {
                files.push((path, name));
            }
        }
    }
    files
}

/// Return a portable relative name and whether to descend into this entry.
/// In particular, never follow a directory symlink or a Windows junction.
fn pack_member(path: &Path, prefix: &str) -> Option<(String, bool)> {
    use crate::util::file_system as fs;
    let leaf = path.file_name()?.to_str()?;
    if leaf.starts_with('.') || leaf.contains('\\') {
        return None;
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let meta = fs::symlink_metadata(path)
        .ok()
        .filter(|m| !fs::is_link(m))?;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let meta = fs::metadata(path).ok()?;
    if !meta.is_dir() && (prefix.is_empty() || !meta.is_file()) {
        return None;
    }
    let name = if prefix.is_empty() {
        leaf.to_owned()
    } else {
        format!("{prefix}/{leaf}")
    };
    is_logical_name(&name).then_some((name, meta.is_dir()))
}

/// Lookup checks the same relative name (then appended map extensions)
/// under the mod and game roots before trying the player's Maps folder.
fn pack_overrides(higher: &[&Path], prefix: &str) -> Option<HashSet<String>> {
    let mut names = HashSet::new();
    for root in higher {
        let dir = root.join(prefix);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| crate::util::file_system::is_link(&m)) {
            return None;
        }
        for path in crate::util::case_insensitive_path::native_listing(&dir).unwrap_or_default() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                names.insert(format!("{prefix}/{name}").to_ascii_lowercase());
            }
            if is_loose_map_name(&path)
                && let Some(stem) = path.file_stem().and_then(|n| n.to_str())
            {
                names.insert(format!("{prefix}/{stem}").to_ascii_lowercase());
            }
        }
    }
    Some(names)
}

/// File types that can hold an ordinary custom map in VERA's Maps folder.
pub fn is_custom_map_name(path: &Path) -> bool {
    has_any_extension(path, CUSTOM_MAP_EXTENSIONS)
}

/// Whether `path` names a loose map file by its extension (`.yrm`, `.map`
/// and the rest a map lookup tries).
pub fn is_loose_map_name(path: &Path) -> bool {
    has_any_extension(path, &MAP_EXTENSIONS)
}

/// Whether `path` names a loose classic Red Alert 2 multiplayer map (`.mpr`).
pub(super) fn is_mpr_map_name(path: &Path) -> bool {
    has_any_extension(path, &[MPR_EXTENSION])
}

/// Whether `path` names a loose Yuri's Revenge map archive (`.yro`).
pub(super) fn is_yro_map_name(path: &Path) -> bool {
    has_any_extension(path, LOOSE_YRO_EXTENSIONS)
}

fn has_any_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            extensions
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// Where [`keep_received_map`] keeps a map: its file and that file's name.
pub struct KeptMap {
    pub path: PathBuf,
    pub name: String,
}

/// The names a map is kept under, in the order [`keep_received_map`] tries
/// them: `kept_name`, which [`kept_map_file_name`] gave, then
/// `<stem>-<first 8 hex of its SHA-256>.map` for when another map holds the
/// first.
pub fn kept_map_names(kept_name: &str, sha256: &str) -> [String; 2] {
    let stem = kept_name.strip_suffix(".map").unwrap_or(kept_name);
    let prefix: String = sha256.chars().take(8).collect();
    [kept_name.to_owned(), format!("{stem}-{prefix}.map")]
}

/// Snapshot of the folders a loose map lookup searches, highest priority first.
/// Index by length so offering a whole online catalog only reads plausible matches.
#[derive(Default)]
pub struct KeptMapFiles {
    names: HashSet<String>,
    by_length: HashMap<u64, Vec<MapCopy>>,
}

struct MapCopy {
    name: String,
    path: PathBuf,
    digest: std::cell::OnceCell<Option<String>>,
}

impl KeptMapFiles {
    /// The last folder is the writable Maps tree. Earlier roots are flat.
    pub fn scan(folders: &[&Path]) -> Self {
        let mut files = Self::default();
        let Some((_, higher)) = folders.split_last() else {
            return files;
        };
        for (i, folder) in folders.iter().enumerate() {
            let mut stems = Vec::new();
            let paths =
                crate::util::case_insensitive_path::native_listing(folder).unwrap_or_default();
            let packs = if i == higher.len() {
                nested_map_entries(&paths, higher)
            } else {
                Vec::new()
            };
            let flat = paths.into_iter().filter_map(|path| {
                let name = path.file_name()?.to_str()?.to_owned();
                Some((path, name))
            });
            for (path, name) in flat.chain(packs) {
                if !name.contains('/')
                    && is_loose_map_name(&path)
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    stems.push(stem.to_lowercase());
                }
                if files.names.insert(name.to_lowercase())
                    && is_custom_map_name(&path)
                    && !name.contains('\\')
                    && kept_map_file_name(&name).is_ok()
                    && let Ok(meta) = crate::util::file_system::metadata(&path)
                    && meta.is_file()
                {
                    files
                        .by_length
                        .entry(meta.len())
                        .or_default()
                        .push(MapCopy {
                            path,
                            name,
                            digest: std::cell::OnceCell::new(),
                        });
                }
            }
            // local_map_path_in tries exact names before appended extensions in
            // each folder. A stem can therefore shadow a file in a lower folder.
            files.names.extend(stems);
        }
        files
    }

    pub fn contains_name(&self, name: &str) -> bool {
        self.names.contains(&name.to_lowercase())
    }

    /// Return the matching copy under its actual name and case.
    pub fn existing(&self, length: usize, sha256: &str) -> Option<KeptMap> {
        let copies = self.by_length.get(&(length as u64))?;
        copies.iter().find_map(|copy| {
            // Several catalog entries can share a length. Hash each candidate
            // only once in this scan, when one of those entries needs it.
            let digest = copy.digest.get_or_init(|| {
                let input = read_loose_map_input_bounded(&copy.path, Some(length)).ok()?;
                let (bytes, digest) = input.source.physical_identity()?;
                (bytes == length).then(|| digest.to_owned())
            });
            if digest.as_deref() != Some(sha256) {
                return None;
            }
            Some(KeptMap {
                path: copy.path.clone(),
                name: copy.name.clone(),
            })
        })
    }
}

/// Keeps a map downloaded or received in a room in VERA's `maps_dir`, never
/// the retail installation; Choose Map lists it from there, so the player can
/// host it later. `host_file` is the host's logical map name and `bytes` the
/// verified file. An existing copy with the same bytes is reused under
/// its original name. A new copy takes the first free name from [`kept_map_names`].
pub fn keep_received_map(
    maps_dir: &Path,
    ra2_dir: &Path,
    host_file: &str,
    bytes: &[u8],
) -> Result<KeptMap> {
    keep_received_map_with_names(maps_dir, ra2_dir, host_file, bytes, |_| false)
}

/// Also reserve names that are already selectable without a loose file, such as
/// a catalog entry in a MIX archive.
pub fn keep_received_map_with_names(
    maps_dir: &Path,
    ra2_dir: &Path,
    host_file: &str,
    bytes: &[u8],
    occupied: impl Fn(&str) -> bool,
) -> Result<KeptMap> {
    let name = kept_map_file_name(host_file)?;
    let digest = sha256_hex(bytes);
    let folders: Vec<_> = mod_dir().into_iter().chain([ra2_dir, maps_dir]).collect();
    // Serialize desktop writers across the lookup and save, even when two rooms
    // send identical bytes with different names. The browser VFS runs synchronously.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let lock = (|| -> Result<std::fs::File> {
        crate::util::file_system::create_dir_all(maps_dir)?;
        let file = cache::open_regular(&maps_dir.join(".keep-map.lock"), true, true)?;
        file.lock()?;
        Ok(file)
    })();
    let files = KeptMapFiles::scan(&folders);
    if let Some(kept) = files.existing(bytes.len(), &digest) {
        return Ok(kept);
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let _lock = lock?;
    for name in kept_map_names(&name, &digest) {
        if !files.contains_name(&name)
            && !occupied(&name)
            && write_kept_map(maps_dir, &name, bytes)?
        {
            return Ok(KeptMap {
                path: maps_dir.join(&name),
                name,
            });
        }
    }
    anyhow::bail!("other maps already hold the names {name} and its alternative")
}

/// Writes a new `name` in `maps_dir`; false when the file system says that
/// name is already taken by a spelling the directory scan did not match.
fn write_kept_map(maps_dir: &Path, name: &str, bytes: &[u8]) -> Result<bool> {
    crate::util::file_system::create_dir_all(maps_dir)?;
    match crate::util::file_system::write_new(maps_dir.join(name), bytes) {
        Ok(()) => Ok(true),
        #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub fn load_received_asset(
    directory: &Path,
    digest: &str,
    length: usize,
    resource: TransferResource,
) -> Result<LoadedTransferAsset> {
    anyhow::ensure!(
        valid_source_sha256(digest) && length > 0 && length <= resource.limit(),
        "invalid cached map identity"
    );
    let cache = cache::Cache::open(directory, false, cache::Limits::default())?;
    let path = cache.path(digest, resource)?;
    let mut input = read_loose_map_input_bounded(&path, Some(resource.limit()))?;
    anyhow::ensure!(
        input.source.physical_identity() == Some((length, digest)),
        "cached map identity differs"
    );
    let content = decode_transfer(&input.bytes, resource)?;
    cache.make_room(&path, 0)?;
    let LoadedMapSource::Loose { cache_lease, .. } = &mut input.source else {
        unreachable!("loose cache input");
    };
    *cache_lease = cache.pin(&path)?;
    Ok(LoadedTransferAsset {
        source: input.source,
        content,
    })
}

pub fn asset_map_candidates(map_name: &str) -> Vec<String> {
    let mut names = Vec::new();
    names.push(map_name.to_string());
    let has_extension = Path::new(map_name).extension().is_some();
    if !has_extension {
        for ext in MAP_EXTENSIONS {
            names.push(format!("{map_name}.{ext}"));
        }
    }
    names
}

fn load_map_from_path_with_source(path: &Path) -> Result<LoadedMap> {
    decode_map(read_loose_map_input(path)?)
}

/// Try loading .mmx map files from a list of candidates.
pub fn try_load_mmx(ra2_dir: &Path, names: &[&str]) -> Result<LoadedMap> {
    for &name in names {
        let path: PathBuf = ra2_dir.join(name);
        if crate::util::file_system::exists(&path) {
            match load_map_from_path_with_source(&path) {
                Ok(loaded) => {
                    log::info!("Loaded map from {}", name);
                    return Ok(loaded);
                }
                Err(err) => {
                    log::warn!("Failed to load {}: {:#}", name, err);
                }
            }
        }
    }
    Err(anyhow::anyhow!(
        "No .mmx map files found in {}",
        ra2_dir.display()
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;

    /// A fresh temporary directory, in `util::test_fixture`.
    pub use crate::util::test_fixture::TestDirectory;

    /// [`install_received_asset`] for an authored map, with its INI.
    pub fn install_received_map(
        directory: &Path,
        bytes: Vec<u8>,
        digest: &str,
        length: usize,
    ) -> Result<LoadedMapIni> {
        let LoadedTransferAsset {
            source,
            content: TransferContent::Scenario(ini),
        } = install_received_asset(directory, bytes, digest, length, TransferResource::Map)?
        else {
            anyhow::bail!("an authored map installs as a scenario");
        };
        Ok(LoadedMapIni { source, ini })
    }

    /// A new-format MIX with these entries, in `assets::mix_archive`.
    pub use crate::assets::mix_archive::test_support::make_new_format_mix_bytes;
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::test_support::{TestDirectory, make_new_format_mix_bytes};

    #[cfg(all(unix, not(target_os = "horizon")))]
    #[test]
    fn map_readers_reject_symlinks_for_regular_files() {
        let dir = TestDirectory::new("regular-file");
        dir.write("real.map", b"map");
        let file = dir.path().join("real.map");
        let link = dir.path().join("link.map");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(super::cache::open_regular(&file, false, false).is_ok());
        assert!(crate::util::file_system::regular_file(&file).is_ok());
        assert!(super::cache::open_regular(&link, false, false).is_err());
        assert!(crate::util::file_system::regular_file(&link).is_err());
    }

    #[test]
    fn replay_finds_recorded_bytes_behind_a_mods_same_named_map() {
        let retail = TestDirectory::new("retail-recorded-scenario");
        let selected_mod = TestDirectory::new("mod-same-named-scenario");
        retail.write("opening.map", b"recorded retail scenario");
        selected_mod.write("opening.map", b"conflicting mod scenario");
        let digest = crate::util::sha256::sha256_hex(b"recorded retail scenario");
        assert_eq!(
            super::matching_loose_map_path(
                retail.path(),
                Some(selected_mod.path()),
                "opening.map",
                &digest
            ),
            Some(retail.path().join("opening.map")),
        );
    }

    #[cfg(unix)]
    #[test]
    fn saved_loose_path_stays_readable_across_readers_and_platforms() {
        use super::LoadedMapSource;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;

        let loose = |path| LoadedMapSource::Loose {
            path,
            cache_lease: Default::default(),
            payload_len: 12,
            source_sha256: "saved-digest".into(),
        };
        let ordinary = loose("maps/Mission.map".into());
        let old = serde_json::to_value(&ordinary).unwrap();
        assert_eq!(old["path"], "maps/Mission.map");
        assert!(old.get("native_path").is_none());
        assert_eq!(
            serde_json::from_value::<LoadedMapSource>(old).unwrap(),
            ordinary
        );

        let path = std::ffi::OsStr::from_bytes(b"/game/\xff/Mission.map");
        let source = loose(path.into());
        let mut wire = serde_json::to_value(&source).unwrap();
        assert_eq!(
            wire["native_path"]["Unix"],
            serde_json::json!(path.as_bytes())
        );
        #[derive(serde::Deserialize)]
        struct OldLooseFields {
            path: PathBuf,
        }
        let old: OldLooseFields = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(old.path, PathBuf::from("Mission.map"));
        assert_eq!(
            serde_json::from_value::<LoadedMapSource>(wire.clone()).unwrap(),
            source
        );

        // A Windows save with a non-Unicode parent retains the same portable name.
        let windows: Vec<u16> = [0xd800, b'\\' as u16]
            .into_iter()
            .chain("Mission.map".encode_utf16())
            .collect();
        wire["native_path"] = serde_json::json!({ "Windows": windows });
        let foreign: LoadedMapSource = serde_json::from_value(wire).unwrap();
        assert_eq!(foreign, loose("Mission.map".into()));
    }

    #[test]
    fn exports_and_downloads_reuse_identical_legacy_files_before_creating_a_map() {
        let game = TestDirectory::new("old-map-game");
        let maps = TestDirectory::new("old-map-copies");
        let export = b"[Basic]\nName=Generated\n";
        let legacy = format!("rmap42-{}.YRM", &sha256_hex(export)[..8]);
        maps.write(&legacy, export);
        let other = b"[Basic]\nName=Manually renamed\n";
        maps.write("My favorite.MpR", other);
        let kept = keep_received_map(maps.path(), game.path(), "rmap42", export).unwrap();
        assert_eq!(kept.name, legacy);
        let kept =
            keep_received_map(maps.path(), game.path(), "Community/Arena.yrm", other).unwrap();
        assert_eq!(kept.name, "My favorite.MpR");
        assert!(!maps.path().join("Arena.map").exists());
        assert!(!maps.path().join("rmap42.map").exists());
    }

    use super::test_support::install_received_map;
    use super::*;
    use crate::assets::mix_hash::mix_hash;

    const SOURCE_TEST_MAP: &[u8] = b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n";
    // SHA-256 independently computed from the literal raw INI buffer, not from
    // its parsed or normalized representation.
    const SOURCE_TEST_MAP_SHA256: &str =
        "889a91e6c8652968c930f40cfe998f2c0f4152d3f4b10b6af1a8c8e9a7c6e814";

    #[test]
    fn nested_map_lookup_loads_and_reuses_the_selected_pack_copy() {
        let game = TestDirectory::new("pack-game");
        let maps = TestDirectory::new("pack-maps");
        let name = "Pack A/雪/Arena.YRM";
        std::fs::create_dir_all(maps.path().join("Pack A/雪")).unwrap();
        maps.write("Arena.YRM", b"unrelated root copy");
        maps.write(name, SOURCE_TEST_MAP);

        let path = local_map_path_in(None, game.path(), Some(maps.path()), name).unwrap();
        let loaded = decode_map(read_loose_map_input(&path).unwrap()).unwrap();
        assert_eq!(
            loaded.source.physical_identity(),
            Some((SOURCE_TEST_MAP.len(), SOURCE_TEST_MAP_SHA256))
        );
        let kept =
            keep_received_map(maps.path(), game.path(), "renamed.map", SOURCE_TEST_MAP).unwrap();
        assert_eq!(kept.name, name);
        assert_eq!(kept.path, path);
        assert!(!maps.path().join("renamed.map").exists());
    }

    #[test]
    fn transferred_named_retail_wrappers_keep_description_alignment_and_checksum() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let root = TestDirectory::new("received-retail-wrappers");
        for name in ["Hills.mmx", "Dustbowl.mmx", "RiverRam.yro"] {
            let bytes = assets
                .get(name)
                .unwrap_or_else(|| panic!("missing retail {name}"));
            let digest = sha256_hex(&bytes);
            let loaded = install_received_map(root.path(), bytes.clone(), &digest, bytes.len())
                .unwrap_or_else(|error| panic!("retail {name}: {error}"));
            assert_eq!(
                loaded.source.physical_identity(),
                Some((bytes.len(), digest.as_str()))
            );
        }
    }

    #[test]
    fn a_saved_map_path_counts_only_inside_a_map_folder() {
        let game = Path::new("/games/ra2");
        let folder = |path: &Path| saved_map_folder_in([game], path);
        assert_eq!(folder(&game.join("Maps/mission.map")), Some(game));
        assert_eq!(folder(&game.join("../outside/mission.map")), None);
        assert_eq!(folder(Path::new("/games/ra2-other/mission.map")), None);
        assert_eq!(folder(game), None, "the folder itself is no map");
        for unnamed in ["", "/"] {
            let path = Path::new(unnamed).join("mission.map");
            assert_eq!(
                saved_map_folder_in([Path::new(unnamed)], &path),
                None,
                "an unset folder or a root holds nothing: {unnamed:?}"
            );
        }
    }

    #[test]
    fn network_effective_digest_uses_existing_include_expansion_and_rejects_missing_closure() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = TestDirectory::new("network-map-includes");
            let mut bytes = SOURCE_TEST_MAP.to_vec();
            bytes.extend_from_slice(b"\n[#include]\n0=child.ini\n");
            root.write("Shared.map", &bytes);
            root.write("child.ini", b"[General]\nBuildSpeed=.5\n");
            let a = AssetManager::from_loose_root_for_test(root.path());
            let first = load_network_map_ini(root.path(), "Shared.map", &a).unwrap();
            root.write("child.ini", b"[General]\nBuildSpeed=.7\n");
            let b = AssetManager::from_loose_root_for_test(root.path());
            let second = load_network_map_ini(root.path(), "Shared.map", &b).unwrap();
            assert_eq!(
                first.source.physical_identity(),
                second.source.physical_identity()
            );
            assert_eq!(
                effective_network_map_digest(&first.ini, false, false)
                    != effective_network_map_digest(&second.ini, false, false),
                ares_way
            );
            std::fs::remove_file(root.path().join("child.ini")).unwrap();
            let c = AssetManager::from_loose_root_for_test(root.path());
            assert_eq!(
                load_network_map_ini(root.path(), "Shared.map", &c).is_err(),
                ares_way
            );
            if ares_way {
                root.write("child.ini", SOURCE_TEST_MAP);
                let bytes = b"[#include]\n0=child.ini\n".to_vec();
                let loaded = install_received_map(
                    &root.path().join("cache"),
                    bytes.clone(),
                    &sha256_hex(&bytes),
                    bytes.len(),
                )
                .unwrap();
                let assets = AssetManager::from_loose_root_for_test(root.path());
                let loaded =
                    resolve_network_map_ini(loaded, &assets, false, "Included.map").unwrap();
                validate_network_map_content(&loaded.ini, false).unwrap();
            }
        }
    }

    #[test]
    fn a_loose_map_expands_phobos_directives_in_every_build() {
        // A map's `[$Include]` and `$Inherits=` are data: they expand in a
        // stock-way read and on every build, like the rules' own directives.
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = TestDirectory::new("map-phobos-directives");
            let mut bytes = SOURCE_TEST_MAP.to_vec();
            bytes.extend_from_slice(
                b"\n[$Include]\n0=child.ini\n\
                  [Child]\n$Inherits=Base\nOwn=map\n\
                  [Base]\nInherited=parent\n",
            );
            root.write("Shared.map", &bytes);
            root.write("child.ini", b"[Included]\nValue=child\n");
            let assets = AssetManager::from_loose_root_for_test(root.path());
            let ini = read_effective_loose_map_ini(&root.path().join("Shared.map"), &assets)
                .expect("a loose map with directives");
            let read = |section: &str, key: &str| {
                ini.section(section)
                    .and_then(|section| section.read_name(key, usize::MAX))
                    .map(str::to_owned)
            };
            assert_eq!(read("Included", "Value").as_deref(), Some("child"));
            assert_eq!(read("Child", "Inherited").as_deref(), Some("parent"));
            assert_eq!(read("Child", "Own").as_deref(), Some("map"));
        }
    }

    #[test]
    fn an_encrypted_map_that_does_not_open_is_refused_not_read_empty() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let root = TestDirectory::new("encrypted-map");
        let sealed = seal(b"[Basic]\nName=Sealed\n", 16, 9);
        let mut damaged = sealed.clone();
        *damaged.last_mut().unwrap() = b'x'; // the last block's tag
        root.write("sealed.map", &sealed);
        root.write("damaged.map", &damaged);
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let read = load_network_map_ini(root.path(), "sealed.map", &assets).unwrap();
        assert_eq!(read.ini.section("Basic").and_then(|basic| basic.get_for_test("Name")), Some("Sealed"));
        assert!(load_network_map_ini(root.path(), "damaged.map", &assets).is_err());
        let upload = prepare_transfer_map_source(&read.source, &assets).unwrap();
        assert_eq!(upload.read(&sha256_hex(&sealed), sealed.len()).unwrap(), sealed);
    }

    #[test]
    fn encrypted_archive_maps_are_playable_but_never_uploaded_as_plaintext() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let directory = TestDirectory::new("sealed-mix-source");
        let archive = make_new_format_mix_bytes(&[("Hidden.MAP", SOURCE_TEST_MAP)]);
        directory.write("protected.mix", &seal(&archive, 128, 9));
        let mut assets = AssetManager::from_loose_root_for_test(directory.path());
        assets.load_all_disk_mixes().unwrap();
        let loaded = load_map_by_name_or_path_with_assets(directory.path(), "Hidden.MAP", &assets)
            .expect("play the encrypted map locally");
        assert!(matches!(&loaded.source, LoadedMapSource::Mix { .. }));
        assert!(prepare_transfer_map_source(&loaded.source, &assets).is_err());
    }

    #[test]
    fn a_saved_map_is_read_again_only_when_its_bytes_are_the_saved_ones() {
        use crate::assets::asset_manager::MediaArchiveMode;

        let base = crate::assets::asset_manager::test_support::audio_test_install("map-reread");
        let map = [SOURCE_TEST_MAP, b"[VeraUI]\nParts=Score\n"].concat();
        std::fs::write(base.path().join("Arena.map"), &map).unwrap();
        let assets = AssetManager::new(base.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let saved = map_source_identity(base.path(), "Arena.map", &assets).unwrap();

        let ini = reread_saved_map_ini(&saved, base.path(), None, &assets)
            .unwrap()
            .expect("an authored map");
        assert!(ini.section("VeraUI").is_some());

        std::fs::write(base.path().join("Arena.map"), SOURCE_TEST_MAP).unwrap();
        assert!(reread_saved_map_ini(&saved, base.path(), None, &assets).is_err());

        let generated = LoadedMapSource::Generated {
            seed_name: "RandMap.Sed".into(),
            seed_source: None,
        };
        assert!(
            reread_saved_map_ini(&generated, base.path(), None, &assets)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn loose_wrapped_map_hashes_container_and_preserves_map_entry_selection() {
        let directory = TestDirectory::new("wrapped-source");
        // Deliberately larger than the actual map: the shared selector must
        // skip the description even though it sorts entries by descending size.
        let description = format!("[MultiMaps]\n1={}\n", "description".repeat(30));
        let archive = make_new_format_mix_bytes(&[
            ("description.ini", description.as_bytes()),
            ("Arena.MAP", SOURCE_TEST_MAP),
        ]);
        directory.write("Arena.mmx", &archive);
        directory.write("broken.mmx", b"not a map");
        let loaded = try_load_mmx(directory.path(), &["broken.mmx", "Arena.mmx"])
            .expect("skip failed candidate and load wrapped map");

        assert_eq!(loaded.map.header.theater, "TEMPERATE");
        assert_eq!(
            loaded.source,
            LoadedMapSource::Loose {
                cache_lease: Default::default(),
                path: directory.path().join("Arena.mmx"),
                payload_len: archive.len(),
                source_sha256: sha256_hex(&archive),
            }
        );
        assert_ne!(sha256_hex(&archive), SOURCE_TEST_MAP_SHA256);
        let metadata = read_map_ini_for_metadata(&directory.path().join("Arena.mmx"))
            .expect("metadata scan selects the same map entry");
        assert!(metadata.section("Map").is_some());
        let direct = map_file::load_from_path(&directory.path().join("Arena.mmx"))
            .expect("shared disk loader retains wrapped map support");
        assert_eq!(direct.header.theater, loaded.map.header.theater);
    }

    #[test]
    fn archived_map_source_hashes_extracted_entry_not_container() {
        let directory = TestDirectory::new("mix-source");
        let archive = make_new_format_mix_bytes(&[("Arena.MAP", SOURCE_TEST_MAP)]);
        directory.write("Arena.YRO", &archive);
        let mut assets = AssetManager::from_loose_root_for_test(directory.path());
        assert!(
            assets
                .register_loose_yro_archive(&directory.path().join("Arena.YRO"))
                .expect("register scenario archive")
        );
        let loaded = load_map_by_name_or_path_with_assets(directory.path(), "Arena.MAP", &assets)
            .expect("load actual archived map entry");

        assert_eq!(loaded.map.header.theater, "TEMPERATE");
        assert_eq!(
            loaded.source,
            LoadedMapSource::Mix {
                logical_name: "Arena.MAP".to_string(),
                source_archive: "Arena.YRO".to_string(),
                entry_id: mix_hash("Arena.MAP"),
                payload_len: SOURCE_TEST_MAP.len(),
                source_sha256: SOURCE_TEST_MAP_SHA256.to_string(),
            }
        );
        assert_ne!(sha256_hex(&archive), SOURCE_TEST_MAP_SHA256);
        let upload = prepare_transfer_map_source(&loaded.source, &assets).unwrap();
        assert_eq!(upload.read(SOURCE_TEST_MAP_SHA256, SOURCE_TEST_MAP.len()).unwrap(), SOURCE_TEST_MAP);
    }

    #[test]
    fn map_extension_predicates_share_the_declared_vocabulary() {
        for ext in CUSTOM_MAP_EXTENSIONS
            .iter()
            .chain(INSTALLED_MULTIPLAYER_MAP_EXTENSIONS)
            .chain(LOOSE_YRO_EXTENSIONS)
        {
            assert!(
                MAP_EXTENSIONS.contains(ext),
                "extension {ext} should belong to MAP_EXTENSIONS"
            );
        }

        assert!(is_loose_map_name(Path::new("arena.MMX")));
        assert!(is_loose_map_name(Path::new("arena.YRO")));
        assert!(is_loose_map_name(Path::new("arena.map")));
        assert!(is_loose_map_name(Path::new("arena.MPR")));
        assert!(is_loose_map_name(Path::new("arena.YrM")));
        assert!(!is_loose_map_name(Path::new("arena.pkt")));

        assert!(is_custom_map_name(Path::new("arena.MAP")));
        assert!(is_custom_map_name(Path::new("arena.yrm")));
        assert!(is_custom_map_name(Path::new("arena.MPR")));
        assert!(!is_custom_map_name(Path::new("arena.mmx")));
        assert!(!is_custom_map_name(Path::new("arena.yro")));

        assert!(is_mpr_map_name(Path::new("arena.MPR")));
        assert!(!is_mpr_map_name(Path::new("arena.yrm")));

        assert!(is_yro_map_name(Path::new("arena.YRO")));
        assert!(!is_yro_map_name(Path::new("arena.mmx")));
        assert!(!is_loose_map_name(Path::new("arena")));
        assert!(!is_custom_map_name(Path::new("arena")));
    }
}
