//! Composite `ActiveMod` builder for experimental Multi-Mod Mode.
//!
//! Assembles 2..=32 installed mods in user-selected load order into one
//! ephemeral `ModFolder::Prepared` plus a merged `ModDefinition` so
//! `AssetManager`, `rules`, `map`, `render`, `audio`, `i18n`, `net`,
//! `app::mod_files`, and `app::restart` all run unchanged.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::app::mod_additions::is_pure_addition_mod;
use crate::app::mods::{ActiveMod, find_folder, holds_encrypted_files, left_by_a_system};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode, mod_resources_for_media};
use crate::assets::mod_definition::{ModDefinition, ResourceConfig};
use crate::util::archive_names::ArchiveNames;
use crate::util::case_insensitive_path;
use crate::util::config::PathsConfig;
use crate::util::content_crypt;
use crate::util::file_system;
use crate::util::ini_roots::{IniProfile, IniRootConfig};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use crate::util::mod_package::StackFolder;
use crate::util::mod_package::{ModFolder, is_mod_strings_file};
use crate::util::multi_mod_manifest::{
    ADDITIONS_MANIFEST, DIR_NAME, MAX_MOD_LAYERS, MapAdditionsManifest, WASM_MANIFEST,
    WasmLayerEntry, WasmOrderManifest, composite_folder_key,
};
use crate::util::version::version_serves;

mod includes;

use includes::{IncludePlan, LooseFile, ModFiles, StagedInclude};

/// One validated input mod opened before staging.
struct SourceMod {
    folder: String,
    dir: ModFolder,
    definition: ModDefinition,
    resources: ResourceConfig,
    title: String,
    is_classic_ra2: bool,
    has_client_install: bool,
    pure_additions: bool,
}

#[derive(Clone, Copy)]
struct CoreSlotSpec {
    ini_key: &'static str,
    stem: &'static str,
    stock_yr: &'static str,
    stock_ra2: &'static str,
    get: fn(&IniRootConfig) -> Option<&str>,
    set: fn(&mut IniRootConfig, Option<String>),
}

const CORE_SLOTS: [CoreSlotSpec; 11] = [
    CoreSlotSpec {
        ini_key: "Rules",
        stem: "rules",
        stock_yr: "rulesmd.ini",
        stock_ra2: "rules.ini",
        get: |c| c.rules.as_deref(),
        set: |c, v| c.rules = v,
    },
    CoreSlotSpec {
        ini_key: "Art",
        stem: "art",
        stock_yr: "artmd.ini",
        stock_ra2: "art.ini",
        get: |c| c.art.as_deref(),
        set: |c, v| c.art = v,
    },
    CoreSlotSpec {
        ini_key: "AI",
        stem: "ai",
        stock_yr: "aimd.ini",
        stock_ra2: "ai.ini",
        get: |c| c.ai.as_deref(),
        set: |c, v| c.ai = v,
    },
    CoreSlotSpec {
        ini_key: "Sound",
        stem: "sound",
        stock_yr: "soundmd.ini",
        stock_ra2: "sound.ini",
        get: |c| c.sound.as_deref(),
        set: |c, v| c.sound = v,
    },
    CoreSlotSpec {
        ini_key: "Eva",
        stem: "eva",
        stock_yr: "evamd.ini",
        stock_ra2: "eva.ini",
        get: |c| c.eva.as_deref(),
        set: |c, v| c.eva = v,
    },
    CoreSlotSpec {
        ini_key: "Theme",
        stem: "theme",
        stock_yr: "thememd.ini",
        stock_ra2: "theme.ini",
        get: |c| c.theme.as_deref(),
        set: |c, v| c.theme = v,
    },
    CoreSlotSpec {
        ini_key: "Battle",
        stem: "battle",
        stock_yr: "battlemd.ini",
        stock_ra2: "battle.ini",
        get: |c| c.battle.as_deref(),
        set: |c, v| c.battle = v,
    },
    CoreSlotSpec {
        ini_key: "Mission",
        stem: "mission",
        stock_yr: "missionmd.ini",
        stock_ra2: "mission.ini",
        get: |c| c.mission.as_deref(),
        set: |c, v| c.mission = v,
    },
    CoreSlotSpec {
        ini_key: "MapSelect",
        stem: "mapsel",
        stock_yr: "mapselmd.ini",
        stock_ra2: "mapsel.ini",
        get: |c| c.mapsel.as_deref(),
        set: |c, v| c.mapsel = v,
    },
    CoreSlotSpec {
        ini_key: "Modes",
        stem: "modes",
        stock_yr: "mpmodesmd.ini",
        stock_ra2: "mpmodes.ini",
        get: |c| c.modes.as_deref(),
        set: |c, v| c.modes = v,
    },
    CoreSlotSpec {
        ini_key: "MapCatalog",
        stem: "mapcatalog",
        stock_yr: "missionsmd.pkt",
        stock_ra2: "missions.pkt",
        get: |c| c.map_catalog.as_deref(),
        set: |c, v| c.map_catalog = v,
    },
];

/// Compose the ordered mods named in `folders` from `paths.mods_dir()`.
pub fn compose(
    paths: &PathsConfig,
    folders: &[String],
    media_mode: MediaArchiveMode,
) -> Result<ActiveMod, String> {
    compose_in(&paths.mods_dir(), folders, media_mode)
}

/// Compose the ordered mods named in `folders` from an explicit `mods_dir`.
pub fn compose_in(
    mods_dir: &Path,
    folders: &[String],
    media_mode: MediaArchiveMode,
) -> Result<ActiveMod, String> {
    if folders.len() < 2 {
        return Err("Multi-Mod Mode requires at least two mods to compose".to_owned());
    }
    if folders.len() > MAX_MOD_LAYERS {
        return Err(format!(
            "Multi-Mod Mode supports at most {MAX_MOD_LAYERS} mods at once"
        ));
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let stack = StackFolder::create(mods_dir)
        .map_err(|error| format!("Could not create multi-mod staging directory: {error}"))?;

    let mut seen_folders = HashSet::new();
    let mut sources = Vec::with_capacity(folders.len());
    let base_ini = IniRootConfig::default();
    let version = env!("VERA20K_VERSION");

    for wanted in folders {
        let Some((folder, raw_dir)) = find_folder(mods_dir, wanted) else {
            return Err(crate::i18n::tr_fill(
                "VERA:ModNotFound",
                &[("mod", wanted), ("folder", &mods_dir.display())],
            ));
        };
        if !seen_folders.insert(folder.to_ascii_lowercase()) {
            return Err(format!("Mod {folder:?} is listed more than once"));
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let opened = stack.open_mod(&raw_dir);
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let opened = ModFolder::open(&raw_dir, None);
        let dir = opened.map_err(|error| format!("Could not load mod {folder}: {error}"))?;
        if !crate::util::content_crypt::installed() && holds_encrypted_files(&dir) {
            let title = ModDefinition::read(&dir)
                .map(|info| info.title(&folder))
                .unwrap_or_else(|_| folder.clone());
            return Err(crate::i18n::tr_fill("VERA:ModEncrypted", &[("mod", &title)]));
        }
        let definition = ModDefinition::read(&dir)?;
        let title = definition.title(&folder);
        if let Some(needs) = definition
            .needs
            .as_deref()
            .filter(|needs| !version_serves(version, needs))
        {
            return Err(crate::i18n::tr_fill(
                "VERA:ModNeedsNewer",
                &[("mod", &title), ("needs", &needs), ("version", &version)],
            ));
        }
        let resources = mod_resources_for_media(&dir, &definition, &base_ini, media_mode)
            .map_err(|error| format!("{title}: {error}"))?;
        let is_classic_ra2 = resources
            .ini
            .rules
            .as_deref()
            .is_some_and(|rules| rules.eq_ignore_ascii_case("rules.ini"))
            || resources.archives.expansion_prefix.eq_ignore_ascii_case("expand");
        let has_client_install = resources.client_install.is_some();
        let mut root_names = Vec::new();
        if let Ok(roots) = resources.ini.resolve(|_| true) {
            root_names.extend(roots.files().map(str::to_owned));
        }
        let pure_additions = is_pure_addition_mod(&dir, &root_names);
        sources.push(SourceMod {
            folder,
            dir,
            definition,
            resources,
            title,
            is_classic_ra2,
            has_client_install,
            pure_additions,
        });
    }

    let classic_count = sources.iter().filter(|m| m.is_classic_ra2).count();
    if classic_count > 0 && classic_count < sources.len() {
        return Err(
            "Cannot combine a classic Red Alert 2 mod with a Yuri's Revenge mod in Multi-Mod Mode."
                .to_owned(),
        );
    }
    let client_count = sources.iter().filter(|m| m.has_client_install).count();
    if client_count > 1 {
        return Err(
            "Cannot combine two mods that each ship an external client catalog (Resources/ClientDefinitions.ini)."
                .to_owned(),
        );
    }

    let is_ra2_stack = classic_count == sources.len();
    let expansion_prefix = resolve_expansion_prefix(&sources, is_ra2_stack);

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let stage_root = stack.root().to_path_buf();

    let resolved_folders: Vec<String> = sources.iter().map(|m| m.folder.clone()).collect();
    let composite_key = composite_folder_key(&resolved_folders);

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let stage_root = {
        let root = mods_dir.join(&composite_key);
        file_system::create_dir_all(&root)
            .map_err(|error| format!("Could not create multi-mod staging directory: {error}"))?;
        root
    };

    stage_stack(&sources, &stage_root, is_ra2_stack, &expansion_prefix)?;

    let merged_title = compose_title(&sources);
    let merged_definition = ModDefinition::read(&stage_root)?;

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let folder = ModFolder::from_stack(stack);
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let folder = ModFolder::loose(stage_root);

    Ok(ActiveMod::new(
        composite_key,
        folder,
        merged_title,
        merged_definition,
    ))
}

fn compose_title(sources: &[SourceMod]) -> String {
    let raw = match sources {
        [] => String::new(),
        [only] => only.title.clone(),
        [first, second] => format!("{} + {}", first.title, second.title),
        [first, second, rest @ ..] => {
            format!("{} + {} (+{})", first.title, second.title, rest.len())
        }
    };
    raw.chars()
        .filter(|c| !matches!(c, '\0' | '\r' | '\n'))
        .map(|c| if c == ';' { ',' } else { c })
        .collect()
}

fn resolve_expansion_prefix(sources: &[SourceMod], is_ra2_stack: bool) -> String {
    let stock_yr = ArchiveNames::default().expansion_prefix;
    let default = if is_ra2_stack { "expand" } else { "expandmd" };
    for source in sources.iter().rev() {
        let prefix = source.resources.archives.expansion_prefix.trim();
        if !prefix.is_empty() && !prefix.eq_ignore_ascii_case(&stock_yr) {
            return prefix.to_ascii_lowercase();
        }
    }
    default.to_owned()
}

fn parse_expansion_slot(name: &str, prefix_lower: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    let rest = lower.strip_prefix(prefix_lower)?.strip_suffix(".mix")?;
    if rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_digit()) {
        rest.parse::<u8>().ok()
    } else {
        None
    }
}

fn is_wildcard_mix(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".mix") {
        return None;
    }
    if lower.starts_with("ecache") {
        Some("ecache")
    } else if lower.starts_with("elocal") {
        Some("elocal")
    } else {
        None
    }
}

/// Write bytes into `dest`, creating parent directories and replacing any
/// existing case-variant file inside the staging directory.
fn write_staged_bytes(root: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = root.join(relative);
    if let Some(parent) = dest.parent() {
        file_system::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    // The name may already hold a hard link to a file in the player's own mod
    // folder. Writing in place would change that file too, so replace the name.
    if file_system::exists(&dest) {
        file_system::remove_file(&dest)
            .map_err(|error| format!("Could not replace {}: {error}", dest.display()))?;
    }
    file_system::write(&dest, bytes)
        .map_err(|error| format!("Could not write {}: {error}", dest.display()))
}

fn link_or_copy(source: &Path, dest: &Path) -> Result<(), String> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        ModFolder::link_or_copy_file(source, dest)
            .map_err(|error| format!("Could not stage {}: {error}", source.display()))
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        if let Some(parent) = dest.parent() {
            file_system::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
        let bytes = file_system::read(source)
            .map_err(|error| format!("Could not read {}: {error}", source.display()))?;
        file_system::write(dest, &bytes)
            .map_err(|error| format!("Could not write {}: {error}", dest.display()))
    }
}

fn copy_tree(
    source_dir: &Path,
    dest_dir: &Path,
    name_index: &mut HashMap<PathBuf, PathBuf>,
    relative_dir: &Path,
) -> Result<(), String> {
    file_system::create_dir_all(dest_dir)
        .map_err(|error| format!("Could not create {}: {error}", dest_dir.display()))?;
    let entries = case_insensitive_path::native_listing(source_dir)
        .map_err(|error| format!("Could not list {}: {error}", source_dir.display()))?;
    for entry in entries {
        let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if left_by_a_system(name) {
            continue;
        }
        let rel = relative_dir.join(name);
        let rel_key = PathBuf::from(rel.to_string_lossy().to_ascii_lowercase());
        if file_system::is_dir(&entry) {
            let (target_dir, child_rel) = if let Some(existing) = name_index.get(&rel_key).cloned() {
                let d = dest_dir.join(
                    existing
                        .file_name()
                        .unwrap_or(entry.file_name().unwrap_or_default()),
                );
                (d, existing)
            } else {
                let d = dest_dir.join(name);
                name_index.insert(rel_key, rel.clone());
                (d, rel)
            };
            copy_tree(&entry, &target_dir, name_index, &child_rel)?;
        } else if file_system::is_file(&entry) {
            if let Some(existing_rel) = name_index.get(&rel_key) {
                let existing_path = if let Some(parent) = dest_dir.ancestors().nth(relative_dir.components().count()) {
                    parent.join(existing_rel)
                } else {
                    dest_dir.join(name)
                };
                if existing_path != dest_dir.join(name) {
                    let _ = file_system::remove_file(&existing_path);
                }
            }
            let target = dest_dir.join(name);
            link_or_copy(&entry, &target)?;
            name_index.insert(rel_key, rel);
        }
    }
    Ok(())
}

/// Whether this INI's includes are read the Ares way. In a document that also
/// has `[$Include]`, its `[#include]` does nothing and must stay that way.
fn uses_ares_includes(bytes: &[u8]) -> bool {
    let (has_phobos, has_ares) = detect_include_dialects(bytes);
    has_ares && !has_phobos
}

/// Inspect raw INI text for top-level `[$Include]` or `[#include]` headers.
fn detect_include_dialects(bytes: &[u8]) -> (bool, bool) {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let has = |section: &[u8]| {
        let mut headers = bytes.split(|&b| b == b'\n').filter_map(ini_header);
        headers.any(|name| name.eq_ignore_ascii_case(section))
    };
    (has(b"$Include"), has(b"#include"))
}

/// Rewrite top-level `[#include]` section headers to `[$Include]`, the one
/// dialect a stack's wrapper loads with. Every other byte stays as it is: a
/// mod's INI is often in a local encoding such as GBK. A last line without a
/// line end gets one, since only the old dialect reads it without.
fn normalize_ares_includes_to_phobos(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    for (idx, chunk) in bytes.split_inclusive(|&b| b == b'\n').enumerate() {
        let line = if idx == 0 {
            chunk.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(chunk)
        } else {
            chunk
        };
        if ini_header(line).is_some_and(|name| name.eq_ignore_ascii_case(b"#include")) {
            out.extend_from_slice(b"[$Include]");
            if chunk.ends_with(b"\r\n") {
                out.extend_from_slice(b"\r\n");
            } else if chunk.ends_with(b"\n") {
                out.push(b'\n');
            }
        } else {
            out.extend_from_slice(chunk);
        }
    }
    if out.last().is_some_and(|&b| b != b'\n') {
        out.push(b'\n');
    }
    out
}

/// The section name when `line` is an INI section header. As for the game,
/// it ends at the first `]`, whatever follows.
fn ini_header(line: &[u8]) -> Option<&[u8]> {
    let text = line.trim_ascii().strip_prefix(b"[")?;
    let end = text.iter().position(|&b| b == b']')?;
    Some(text[..end].trim_ascii())
}

/// One map list from several mods' `missionsmd.pkt` files: every listed map
/// once, in load order, and for a map two mods describe the later mod's
/// section. The game reads no includes from this file, so it is merged here.
fn merge_map_catalogs(sources: &[Vec<u8>]) -> Vec<u8> {
    let mut maps: Vec<&[u8]> = Vec::new();
    let mut sections: Vec<(&[u8], Vec<&[u8]>)> = Vec::new();
    for bytes in sources {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let mut own: Vec<(&[u8], Vec<&[u8]>)> = Vec::new();
        let mut in_list = false;
        for line in bytes.split(|&b| b == b'\n') {
            if let Some(name) = ini_header(line) {
                in_list = name.eq_ignore_ascii_case(b"MultiMaps");
                if !in_list {
                    own.push((name, Vec::new()));
                }
                continue;
            }
            let text = line.split(|&b| b == b';').next().unwrap_or_default();
            if in_list {
                let mut parts = text.splitn(2, |&b| b == b'=');
                let map = parts.nth(1).unwrap_or_default().trim_ascii();
                if !map.is_empty() && !maps.iter().any(|known| known.eq_ignore_ascii_case(map)) {
                    maps.push(map);
                }
            } else if let Some((_, lines)) = own.last_mut() {
                let text = text.trim_ascii();
                if !text.is_empty() {
                    lines.push(text);
                }
            }
        }
        for (name, lines) in own {
            match sections
                .iter_mut()
                .find(|(known, _)| known.eq_ignore_ascii_case(name))
            {
                Some(section) => section.1 = lines,
                None => sections.push((name, lines)),
            }
        }
    }
    let mut out = b"[MultiMaps]\n".to_vec();
    for (idx, map) in maps.iter().enumerate() {
        out.extend_from_slice(format!("{}=", idx + 1).as_bytes());
        out.extend_from_slice(map);
        out.push(b'\n');
    }
    for (name, lines) in sections {
        out.extend_from_slice(b"\n[");
        out.extend_from_slice(name);
        out.extend_from_slice(b"]\n");
        for line in lines {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
    }
    out
}

/// Remove entries inside `[$Include]` or `[#include]` sections whose value
/// matches `target_name` (case-insensitively), so an addon layered on top of a
/// custom base root (e.g. `rulesmo.ini`) does not re-include stock `rulesmd.ini`
/// over the base mod.
fn strip_include_target(bytes: &[u8], target_name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut in_include = false;
    for (idx, chunk) in bytes.split_inclusive(|&b| b == b'\n').enumerate() {
        let line = if idx == 0 {
            chunk.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(chunk)
        } else {
            chunk
        };
        let trimmed = line
            .split(|&b| b == b';')
            .next()
            .unwrap_or_default()
            .trim_ascii();
        if let Some(section) = ini_header(line) {
            in_include = section.eq_ignore_ascii_case(b"$Include")
                || section.eq_ignore_ascii_case(b"#include");
            out.extend_from_slice(chunk);
            continue;
        }
        if in_include
            && let Some(pos) = trimmed.iter().position(|&b| b == b'=')
            && trimmed[pos + 1..]
                .trim_ascii()
                .eq_ignore_ascii_case(target_name.as_bytes())
        {
            continue;
        }
        out.extend_from_slice(chunk);
    }
    out
}

enum DeferredRootWrite {
    LinkOrCopy { source: PathBuf, target_name: String },
    Bytes { target_name: String, bytes: Vec<u8> },
}

/// Merge `[Strings]` key=value lines in mod order (case-insensitive keys, later wins).
fn merge_strings_inis(sources: &[PathBuf]) -> Result<Vec<u8>, String> {
    let mut order: Vec<String> = Vec::new();
    let mut values: HashMap<String, (String, String)> = HashMap::new();
    let mut in_strings;

    for path in sources {
        let bytes = file_system::read(path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| format!("{} must be valid UTF-8 to merge: {error}", path.display()))?;
        in_strings = false;
        for raw_line in text.trim_start_matches('\u{feff}').lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                in_strings = header.trim().eq_ignore_ascii_case("Strings");
                continue;
            }
            if !in_strings {
                continue;
            }
            let Some((key, value)) = raw_line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            let lower = key.to_ascii_lowercase();
            if let Some((_, existing_value)) = values.get_mut(&lower) {
                *existing_value = value.to_owned();
            } else {
                order.push(lower.clone());
                values.insert(lower, (key.to_owned(), value.to_owned()));
            }
        }
    }

    let mut out = String::from("[Strings]\n");
    for lower in order {
        if let Some((key, value)) = values.get(&lower) {
            out.push_str(key);
            out.push('=');
            out.push_str(value);
            out.push('\n');
        }
    }
    Ok(out.into_bytes())
}

/// Merge generic INI files (such as `veraui.ini`) section-by-section and
/// key-by-key in mod order (later wins).
fn merge_generic_inis(sources: &[PathBuf]) -> Result<Vec<u8>, String> {
    struct Section {
        name: String,
        key_order: Vec<String>,
        entries: HashMap<String, (String, String)>,
    }

    let mut section_order: Vec<String> = Vec::new();
    let mut sections: HashMap<String, Section> = HashMap::new();

    for path in sources {
        let bytes = file_system::read(path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| format!("{} must be valid UTF-8 to merge: {error}", path.display()))?;
        let mut current_lower: Option<String> = None;
        for raw_line in text.trim_start_matches('\u{feff}').lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let name = header.trim();
                let lower = name.to_ascii_lowercase();
                if !sections.contains_key(&lower) {
                    section_order.push(lower.clone());
                    sections.insert(
                        lower.clone(),
                        Section {
                            name: name.to_owned(),
                            key_order: Vec::new(),
                            entries: HashMap::new(),
                        },
                    );
                }
                current_lower = Some(lower);
                continue;
            }
            let Some(sec_key) = current_lower.as_deref() else {
                continue;
            };
            let Some((key, value)) = raw_line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            if let Some(section) = sections.get_mut(sec_key) {
                let key_lower = key.to_ascii_lowercase();
                if let Some((_, existing_value)) = section.entries.get_mut(&key_lower) {
                    *existing_value = value.to_owned();
                } else {
                    section.key_order.push(key_lower.clone());
                    section
                        .entries
                        .insert(key_lower, (key.to_owned(), value.to_owned()));
                }
            }
        }
    }

    let mut out = String::new();
    for (idx, sec_lower) in section_order.iter().enumerate() {
        if let Some(section) = sections.get(sec_lower) {
            if idx > 0 {
                out.push('\n');
            }
            out.push('[');
            out.push_str(&section.name);
            out.push_str("]\n");
            for key_lower in &section.key_order {
                if let Some((key, value)) = section.entries.get(key_lower) {
                    out.push_str(key);
                    out.push('=');
                    out.push_str(value);
                    out.push('\n');
                }
            }
        }
    }
    Ok(out.into_bytes())
}

/// Assign expansion MIX slot numbers preserving both intra-mod order and
/// cross-mod priority (`M_{i+1}` > `M_i`).
fn assign_expansion_slots(items: &[(usize, u8, PathBuf)]) -> Result<Vec<(u8, PathBuf)>, String> {
    if items.len() > 100 {
        return Err(format!(
            "Multi-Mod Mode supports at most 100 expansion MIX archives combined (found {}).",
            items.len()
        ));
    }
    // Check if there are any collisions at all.
    let mut seen = HashSet::new();
    let has_collision = items.iter().any(|(_, slot, _)| !seen.insert(*slot));
    if !has_collision {
        // Also ensure cross-mod ordering strictly holds; if an earlier mod has
        // a higher slot than a later mod, pack to enforce M_{i+1} > M_i.
        let mut max_prev: Option<(usize, u8)> = None;
        let mut monotonic = true;
        for &(mod_idx, slot, _) in items {
            if let Some((prev_mod, prev_slot)) = max_prev
                && mod_idx > prev_mod
                && slot <= prev_slot
            {
                monotonic = false;
                break;
            }
            max_prev = Some((mod_idx, slot));
        }
        if monotonic {
            return Ok(items.iter().map(|(_, s, p)| (*s, p.clone())).collect());
        }
    }
    // Sort by (mod_idx, orig_slot) ascending, then assign downward from 99.
    let mut ordered = items.to_vec();
    ordered.sort_by_key(|(mod_idx, slot, _)| (*mod_idx, *slot));
    let mut assigned = vec![(0u8, PathBuf::new()); ordered.len()];
    let mut next_max: i16 = 99;
    for idx in (0..ordered.len()).rev() {
        let (_, orig, ref path) = ordered[idx];
        let min_allowed = idx as i16;
        let chosen = if i16::from(orig) <= next_max && i16::from(orig) >= min_allowed {
            i16::from(orig)
        } else {
            next_max
        };
        assigned[idx] = (chosen as u8, path.clone());
        next_max = chosen - 1;
    }
    Ok(assigned)
}

fn find_root_ini_for_slot(source: &SourceMod, slot: CoreSlotSpec, is_ra2_stack: bool) -> Option<(String, PathBuf)> {
    if source.pure_additions {
        return None;
    }
    let stock_name = if is_ra2_stack {
        slot.stock_ra2
    } else {
        slot.stock_yr
    };
    let declared = (slot.get)(&source.resources.ini);
    if let Some(name) = declared
        && let Some(path) = case_insensitive_path::find(&source.dir, name)
        && file_system::is_file(&path)
    {
        return Some((name.to_owned(), path));
    }
    // Fallback: a loose stock-named file in the mod root.
    if let Some(path) = case_insensitive_path::find(&source.dir, stock_name)
        && file_system::is_file(&path)
    {
        let actual = path.file_name()?.to_str()?.to_owned();
        return Some((actual, path));
    }
    None
}

/// Tell apart the files of one name that two mods' INIs include.
/// `roots`: per core slot, the mods' own roots.
fn plan_includes(
    sources: &[SourceMod],
    roots: &[Vec<(usize, String, PathBuf)>],
    is_ra2_stack: bool,
    expansion_prefix: &str,
) -> Result<IncludePlan, String> {
    let mut mods = Vec::with_capacity(sources.len());
    for (mod_idx, source) in sources.iter().enumerate() {
        let mut files = ModFiles {
            is_client: source.has_client_install,
            ..ModFiles::default()
        };
        // Map additions are read one by one and include nothing.
        if source.pure_additions {
            mods.push(files);
            continue;
        }
        files.archived = archived_roots(source, is_ra2_stack, expansion_prefix);
        for (_, name, path) in roots.iter().flatten().filter(|root| root.0 == mod_idx) {
            files.roots.insert(name.to_ascii_lowercase(), path.clone());
        }
        let listing = case_insensitive_path::native_listing(&source.dir)
            .map_err(|error| format!("Could not list {}: {error}", source.dir.display()))?;
        for path in listing {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let key = name.to_ascii_lowercase();
            if files.roots.contains_key(&key)
                || matches!(key.as_str(), "mod.ini" | "veraui.ini")
                || is_mod_strings_file(name)
                || left_by_a_system(name)
                || !file_system::is_file(&path)
            {
                continue;
            }
            let name = name.to_owned();
            files.others.insert(key, LooseFile { name, path });
        }
        mods.push(files);
    }
    let client = sources.iter().find(|source| source.has_client_install);
    let stock_roots = CORE_SLOTS
        .iter()
        .zip(roots)
        .filter(|(slot, roots)| roots.len() > 1 && slot.ini_key != "MapCatalog")
        .map(|(slot, _)| {
            let stock = if is_ra2_stack { slot.stock_ra2 } else { slot.stock_yr };
            (stock, client.and_then(|m| (slot.get)(&m.resources.ini)).unwrap_or(stock))
        })
        // On a client's base root of another name, the mods' roots lose the
        // line that lists this one.
        .filter(|(stock, base)| base.eq_ignore_ascii_case(stock))
        .map(|(stock, _)| stock.to_owned())
        .collect();
    IncludePlan::new(mods, &stock_roots)
}

/// The core roots this mod has only in its expansion archives, and the
/// archived files that those list, by lowercase name.
fn archived_roots(source: &SourceMod, is_ra2_stack: bool, expansion_prefix: &str) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut waiting: Vec<String> = CORE_SLOTS
        .iter()
        .filter(|slot| slot.ini_key != "MapCatalog")
        .filter(|slot| find_root_ini_for_slot(source, **slot, is_ra2_stack).is_none())
        .map(|slot| {
            let stock = if is_ra2_stack { slot.stock_ra2 } else { slot.stock_yr };
            (slot.get)(&source.resources.ini).unwrap_or(stock).to_ascii_lowercase()
        })
        .collect();
    let stock_prefix = if is_ra2_stack { "expand" } else { "expandmd" };
    let mut archives: Vec<(u8, String)> = case_insensitive_path::native_listing(&source.dir)
        .unwrap_or_default()
        .iter()
        .filter_map(|path| path.file_name()?.to_str())
        .filter_map(|name| {
            let slot =
                parse_expansion_slot(name, expansion_prefix).or_else(|| parse_expansion_slot(name, stock_prefix))?;
            Some((slot, name.to_owned()))
        })
        .collect();
    if archives.is_empty() {
        return found;
    }
    let Ok(mut assets) = AssetManager::from_ini_probe_root(&source.dir) else {
        return found;
    };
    // The game asks the highest number first.
    archives.sort_by(|a, b| b.cmp(a));
    for (_, name) in archives {
        if let Err(error) = assets.load_nested(&name) {
            log::warn!("{}: {name} was not searched for INIs: {error}", source.title);
        }
    }
    while let Some(name) = waiting.pop() {
        if found.contains_key(&name) || case_insensitive_path::find(&source.dir, &name).is_some() {
            continue;
        }
        let bytes = assets.get(&name).map(|bytes| content_crypt::decode(bytes, None));
        if let Some(Ok(bytes)) = bytes {
            waiting.extend(includes::listed_names(&bytes));
            found.insert(name, bytes);
        }
    }
    found
}

/// A mod's own core root as the stack's wrapper includes it.
fn layered_root(
    includes: &mut IncludePlan,
    mod_idx: usize,
    bytes: Vec<u8>,
    keep_ares: bool,
) -> Result<Vec<u8>, String> {
    if keep_ares || !uses_ares_includes(&bytes) {
        return Ok(includes.rewrite(mod_idx, bytes));
    }
    includes.normalize_below(mod_idx, &bytes)?;
    Ok(normalize_ares_includes_to_phobos(
        &includes.rewrite(mod_idx, bytes),
    ))
}

fn stage_stack(
    sources: &[SourceMod],
    stage_root: &Path,
    is_ra2_stack: bool,
    expansion_prefix: &str,
) -> Result<(), String> {
    let all_pure_additions = sources.iter().all(|m| m.pure_additions);
    let any_pure_additions = sources.iter().any(|m| m.pure_additions);
    let client_mod = sources.iter().find(|m| m.has_client_install);

    // Track per-mod top-level files claimed by specialized handlers.
    let mut handled_root_files: Vec<HashSet<String>> = vec![HashSet::new(); sources.len()];
    let mut deferred_step1: Vec<DeferredRootWrite> = Vec::new();
    let mut expansion_items: Vec<(usize, u8, PathBuf)> = Vec::new();
    let mut wildcard_items: BTreeMap<&'static str, Vec<(usize, String, PathBuf)>> = BTreeMap::new();
    let mut strings_by_tag: BTreeMap<String, (String, Vec<PathBuf>)> = BTreeMap::new();
    let mut veraui_sources: Vec<PathBuf> = Vec::new();
    let mut rules_wasm_layers: Vec<(usize, WasmLayerEntry, PathBuf)> = Vec::new();
    let mut ui_wasm_layers: Vec<(usize, WasmLayerEntry, PathBuf)> = Vec::new();
    let mut pure_addition_files: Vec<(usize, String, PathBuf)> = Vec::new();

    // 1. Core INI root slots (staged writes deferred until after Step 3 so
    // earlier mods' loose files cannot overwrite core roots or normalized includes).
    let mut merged_files = client_mod
        .map(|m| m.resources.ini.clone())
        .unwrap_or_default();
    let client_has_custom_files = client_mod.is_some_and(|m| {
        let ini = &m.resources.ini;
        ini.profile == IniProfile::Custom
            || ini.theater_suffix.is_some()
            || CORE_SLOTS.iter().any(|slot| (slot.get)(ini).is_some())
    });
    let mut emit_files_section =
        client_has_custom_files || sources.iter().any(|m| m.definition.declares_loading());
    if let Some(suffix) = sources
        .iter()
        .rev()
        .find_map(|m| m.resources.ini.theater_suffix.clone())
    {
        merged_files.theater_suffix = Some(suffix);
        emit_files_section = true;
    }
    if is_ra2_stack {
        // The stack's `mod.ini` names RA2's archives, so nothing later works
        // out that these are RA2 mods: name RA2's files as well.
        emit_files_section = true;
        merged_files.profile = IniProfile::Custom;
        merged_files.rules.get_or_insert_with(|| "rules.ini".to_owned());
        merged_files.art.get_or_insert_with(|| "art.ini".to_owned());
        merged_files.ai.get_or_insert_with(|| "ai.ini".to_owned());
        // As for one RA2 mod: the archives are RA2's, so its modes and maps.
        merged_files
            .modes
            .get_or_insert_with(|| "mpmodes.ini".to_owned());
        merged_files
            .map_catalog
            .get_or_insert_with(|| "missions.pkt".to_owned());
    } else if emit_files_section {
        merged_files.profile = IniProfile::Custom;
        merged_files
            .rules
            .get_or_insert_with(|| "rulesmd.ini".to_owned());
        merged_files
            .art
            .get_or_insert_with(|| "artmd.ini".to_owned());
        merged_files.ai.get_or_insert_with(|| "aimd.ini".to_owned());
    }

    let roots: Vec<Vec<(usize, String, PathBuf)>> = CORE_SLOTS
        .iter()
        .map(|slot| {
            let found = sources.iter().enumerate().filter_map(|(mod_idx, source)| {
                let (name, path) = find_root_ini_for_slot(source, *slot, is_ra2_stack)?;
                Some((mod_idx, name, path))
            });
            found.collect()
        })
        .collect();
    let mut includes = plan_includes(sources, &roots, is_ra2_stack, expansion_prefix)?;

    for (slot, contributors) in CORE_SLOTS.into_iter().zip(roots) {
        let stock_name = if is_ra2_stack {
            slot.stock_ra2
        } else {
            slot.stock_yr
        };
        let base_name = client_mod
            .and_then(|m| (slot.get)(&m.resources.ini))
            .unwrap_or(stock_name);
        let has_custom_base = !base_name.eq_ignore_ascii_case(stock_name);

        for (mod_idx, name, _) in &contributors {
            handled_root_files[*mod_idx].insert(name.to_ascii_lowercase());
        }
        match contributors.as_slice() {
            [] => {}
            [(mod_idx, only_name, only_path)]
                if !has_custom_base || sources[*mod_idx].has_client_install =>
            {
                let key = only_name.to_ascii_lowercase();
                deferred_step1.push(if includes.renames_in(*mod_idx, &key) {
                    let bytes = file_system::read(only_path).map_err(|error| {
                        format!("Could not read {}: {error}", only_path.display())
                    })?;
                    DeferredRootWrite::Bytes {
                        target_name: only_name.clone(),
                        bytes: includes.rewrite(*mod_idx, bytes),
                    }
                } else {
                    DeferredRootWrite::LinkOrCopy {
                        source: only_path.clone(),
                        target_name: only_name.clone(),
                    }
                });
                if !only_name.eq_ignore_ascii_case(stock_name) {
                    emit_files_section = true;
                }
                (slot.set)(&mut merged_files, Some(only_name.clone()));
            }
            many => {
                emit_files_section = true;
                let mut raw_contents = Vec::with_capacity(many.len());
                for (_, _, path) in many {
                    raw_contents.push(file_system::read(path).map_err(|error| {
                        format!("Could not read {}: {error}", path.display())
                    })?);
                }
                if slot.ini_key == "MapCatalog" {
                    let name = format!("mm-{}.pkt", slot.stem);
                    deferred_step1.push(DeferredRootWrite::Bytes {
                        target_name: name.clone(),
                        bytes: merge_map_catalogs(&raw_contents),
                    });
                    (slot.set)(&mut merged_files, Some(name));
                    continue;
                }
                // A client install can keep its base root inside a MIX, where
                // its `[#include]` cannot be rewritten: then the stack loads
                // the Ares way, unless another root needs `[$Include]`.
                let base_in_archive = has_custom_base
                    && !many.iter().any(|(mod_idx, name, _)| {
                        sources[*mod_idx].has_client_install
                            && name.eq_ignore_ascii_case(base_name)
                    });
                let any_phobos = raw_contents.iter().any(|b| detect_include_dialects(b).0);
                let keep_ares = base_in_archive
                    && !any_phobos
                    && raw_contents.iter().any(|b| uses_ares_includes(b));
                // A full copy of the original game's file beside a root of
                // another name goes below every mod's own changes.
                let mut include_names = Vec::with_capacity(many.len());
                if !has_custom_base {
                    for (mod_idx, name, _) in many {
                        let root = name.to_ascii_lowercase();
                        if let Some(copy) = includes.renamed_below(*mod_idx, &root, stock_name)
                            && !include_names.contains(&copy)
                        {
                            include_names.push(copy);
                        }
                    }
                }
                for ((mod_idx, orig_name, _), mut bytes) in many.iter().zip(raw_contents) {
                    let is_client_loose_base = has_custom_base
                        && sources[*mod_idx].has_client_install
                        && orig_name.eq_ignore_ascii_case(base_name);
                    if is_client_loose_base {
                        // Stage the ClientInstall base mod's loose root under
                        // `base_name` itself so `1={base_name}` resolves
                        // directly and includes it exactly once.
                        deferred_step1.push(DeferredRootWrite::Bytes {
                            target_name: base_name.to_owned(),
                            bytes: layered_root(&mut includes, *mod_idx, bytes, keep_ares)?,
                        });
                        continue;
                    }
                    let needs_rename = orig_name.eq_ignore_ascii_case(stock_name)
                        || orig_name.eq_ignore_ascii_case(base_name)
                        || many
                            .iter()
                            .filter(|(_, other, _)| other.eq_ignore_ascii_case(orig_name))
                            .count()
                            > 1;
                    let staged_name = if needs_rename {
                        format!("mm-{mod_idx:02}-{}.ini", slot.stem)
                    } else {
                        orig_name.clone()
                    };
                    // When layering addons on top of a custom base root (e.g.
                    // Mental Omega's rulesmo.ini), strip stock self-includes
                    // (e.g. 1=rulesmd.ini) so the addon layers only its delta.
                    if has_custom_base && !sources[*mod_idx].has_client_install {
                        bytes = strip_include_target(&bytes, stock_name);
                    }
                    deferred_step1.push(DeferredRootWrite::Bytes {
                        target_name: staged_name.clone(),
                        bytes: layered_root(&mut includes, *mod_idx, bytes, keep_ares)?,
                    });
                    include_names.push(staged_name);
                }
                let wrapper_name = format!("mm-{}.ini", slot.stem);
                // Every game expands `[$Include]`; `[#include]` only one read
                // the Ares way, where it would also put an earlier mod's
                // nested files after a later mod's root.
                let mut wrapper = String::from(if keep_ares {
                    "[#include]\n"
                } else {
                    "[$Include]\n"
                });
                wrapper.push_str(&format!("1={base_name}\n"));
                for (i, name) in include_names.iter().enumerate() {
                    wrapper.push_str(&format!("{}={name}\n", i + 2));
                }
                deferred_step1.push(DeferredRootWrite::Bytes {
                    target_name: wrapper_name.clone(),
                    bytes: wrapper.into_bytes(),
                });
                (slot.set)(&mut merged_files, Some(wrapper_name));
            }
        }
    }

    let includes = includes;

    let net_transports: Vec<_> = sources
        .iter()
        .filter_map(|m| m.definition.net_transport.as_ref().map(|t| (&m.folder, t)))
        .collect();
    if net_transports.len() > 1 {
        let names = net_transports
            .iter()
            .map(|(folder, _)| folder.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "Multiple enabled mods declare [NetTransport]: {names}. Keep only one transport mod enabled."
        ));
    }
    let net_transport = net_transports.first().map(|(_, t)| *t);

    // A module with network access belongs to its declaring mod. Reserve
    // the name across all layers, including on case-sensitive filesystems.
    let mut network_module = None;

    // 2. Scan each mod's root for special files.
    for (mod_idx, source) in sources.iter().enumerate() {
        let entries = case_insensitive_path::native_listing(&source.dir)
            .map_err(|error| format!("Could not list {}: {error}", source.dir.display()))?;
        let storage_key = source
            .definition
            .name
            .clone()
            .unwrap_or_else(|| source.folder.clone());
        for entry in entries {
            let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(transport) = net_transport
                && name.eq_ignore_ascii_case(&transport.module)
            {
                if source.definition.net_transport.is_none()
                    || network_module.is_some()
                    || !file_system::is_file(&entry)
                {
                    return Err(format!(
                        "[NetTransport] {} must be a unique file in the declaring mod. Check {}.",
                        transport.module, source.folder
                    ));
                }
                handled_root_files[mod_idx].insert(name.to_ascii_lowercase());
                network_module = Some(entry);
                continue;
            }
            if left_by_a_system(name) || !file_system::is_file(&entry) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if lower == "mod.ini" || lower == "mod-files.txt" {
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if handled_root_files[mod_idx].contains(&lower) {
                continue;
            }
            if is_mod_strings_file(name) {
                strings_by_tag
                    .entry(lower.clone())
                    .or_insert_with(|| (name.to_owned(), Vec::new()))
                    .1
                    .push(entry);
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if lower == "veraui.ini" {
                veraui_sources.push(entry);
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if lower == "rules.wasm" {
                rules_wasm_layers.push((
                    mod_idx,
                    WasmLayerEntry {
                        relative_path: String::new(),
                        label: source.title.clone(),
                        storage_key: storage_key.clone(),
                        rules_layer: None,
                    },
                    entry,
                ));
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if lower == "ui.wasm" {
                ui_wasm_layers.push((
                    mod_idx,
                    WasmLayerEntry {
                        relative_path: String::new(),
                        label: source.title.clone(),
                        storage_key: storage_key.clone(),
                        rules_layer: None,
                    },
                    entry,
                ));
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if source.pure_additions && lower.ends_with(".ini") {
                pure_addition_files.push((mod_idx, name.to_owned(), entry));
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            let stock_exp_prefix = if is_ra2_stack { "expand" } else { "expandmd" };
            let exp_slot = parse_expansion_slot(name, expansion_prefix).or_else(|| {
                (!expansion_prefix.eq_ignore_ascii_case(stock_exp_prefix))
                    .then(|| parse_expansion_slot(name, stock_exp_prefix))
                    .flatten()
            });
            if let Some(slot) = exp_slot {
                expansion_items.push((mod_idx, slot, entry));
                handled_root_files[mod_idx].insert(lower);
                continue;
            }
            if let Some(family) = is_wildcard_mix(name) {
                wildcard_items
                    .entry(family)
                    .or_default()
                    .push((mod_idx, name.to_owned(), entry));
                handled_root_files[mod_idx].insert(lower);
            }
        }
    }

    // 3. Stage general files & subdirectories in load order.
    let mut name_index: HashMap<PathBuf, PathBuf> = HashMap::new();
    for (mod_idx, source) in sources.iter().enumerate() {
        // Pure `[NetTransport]` mods (no gameplay loading declarations, no Wasm
        // gameplay modules, and no loose gameplay files like `.ini`/`.mix`)
        // only contribute their declared transport `.wasm` file so dev
        // `src/`/`scripts/` folders never pollute `mod_files` digests.
        let has_loose_gameplay_file = source
            .definition
            .net_transport
            .as_ref()
            .is_some_and(|transport| {
                case_insensitive_path::native_listing(&source.dir)
                    .unwrap_or_default()
                    .into_iter()
                    .any(|entry| {
                        if !file_system::is_file(&entry) {
                            return false;
                        }
                        let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                            return false;
                        };
                        if left_by_a_system(name)
                            || name.eq_ignore_ascii_case(&transport.module)
                            || crate::app::mod_files::uncompared(name)
                        {
                            return false;
                        }
                        let lower = name.to_ascii_lowercase();
                        !matches!(
                            lower.rsplit_once('.').map(|(_, ext)| ext),
                            Some("md" | "txt" | "pdf" | "png" | "jpg" | "jpeg" | "webp" | "ico")
                        ) && lower != "license"
                            && lower != ".gitignore"
                    })
            });
        let is_pure_net_transport = source.definition.net_transport.is_some()
            && !source.definition.declares_loading()
            && !rules_wasm_layers.iter().any(|(i, _, _)| *i == mod_idx)
            && !ui_wasm_layers.iter().any(|(i, _, _)| *i == mod_idx)
            && !has_loose_gameplay_file;
        if is_pure_net_transport {
            continue;
        }
        let entries = case_insensitive_path::native_listing(&source.dir)
            .map_err(|error| format!("Could not list {}: {error}", source.dir.display()))?;
        for entry in entries {
            let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if left_by_a_system(name) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if file_system::is_dir(&entry) {
                if lower == DIR_NAME {
                    continue;
                }
                let rel = PathBuf::from(name);
                let rel_key = PathBuf::from(&lower);
                let dest_dir = if let Some(existing) = name_index.get(&rel_key) {
                    stage_root.join(existing)
                } else {
                    name_index.insert(rel_key, rel.clone());
                    stage_root.join(name)
                };
                copy_tree(&entry, &dest_dir, &mut name_index, &rel)?;
            } else if file_system::is_file(&entry) {
                if handled_root_files[mod_idx].contains(&lower)
                    || includes.gives_up_name(mod_idx, &lower)
                {
                    continue;
                }
                let rel = PathBuf::from(name);
                let rel_key = PathBuf::from(&lower);
                if let Some(existing) = name_index.get(&rel_key)
                    && *existing != rel
                {
                    let _ = file_system::remove_file(&stage_root.join(existing));
                }
                link_or_copy(&entry, &stage_root.join(name))?;
                name_index.insert(rel_key, rel);
            }
        }
    }

    // 3b. Apply the included files that change and then the deferred Step 1
    // writes (core INI roots, wrappers) after Step 3 so loose files from
    // earlier mods never overwrite them or leave case-variant duplicates on
    // Linux.
    let included = includes.staged()?.into_iter().map(|file| match file {
        StagedInclude::Link { source, name } => DeferredRootWrite::LinkOrCopy {
            source,
            target_name: name,
        },
        StagedInclude::Bytes { name, bytes } => DeferredRootWrite::Bytes {
            target_name: name,
            bytes,
        },
    });
    for write in included.chain(deferred_step1) {
        let target_name = match &write {
            DeferredRootWrite::LinkOrCopy { target_name, .. }
            | DeferredRootWrite::Bytes { target_name, .. } => target_name.clone(),
        };
        let rel = PathBuf::from(&target_name);
        let rel_key = PathBuf::from(target_name.to_ascii_lowercase());
        if let Some(existing) = name_index.get(&rel_key)
            && *existing != rel
        {
            let _ = file_system::remove_file(&stage_root.join(existing));
        }
        match write {
            DeferredRootWrite::LinkOrCopy { source, .. } => {
                link_or_copy(&source, &stage_root.join(&target_name))?;
            }
            DeferredRootWrite::Bytes { bytes, .. } => {
                write_staged_bytes(stage_root, &target_name, &bytes)?;
            }
        }
        name_index.insert(rel_key, rel);
    }

    // 4. Stage expansion MIX archives.
    if !expansion_items.is_empty() {
        let assigned = assign_expansion_slots(&expansion_items)?;
        for (slot, source_path) in assigned {
            let target_name = format!("{expansion_prefix}{slot:02}.mix");
            link_or_copy(&source_path, &stage_root.join(target_name))?;
        }
    }

    // 5. Stage wildcard MIX archives (`ecache*.mix`, `elocal*.mix`) per family.
    // `mount_wildcard_archives` sorts ascending and indexes first-match-wins.
    // Because ASCII digits (`0..9`) sort before `'_'`, whenever 2+ distinct mods
    // contribute to a family we rename every archive in that family so later
    // mods strictly precede earlier mods while preserving intra-mod order.
    for (family, mut group) in wildcard_items {
        let distinct_mods: HashSet<usize> = group.iter().map(|(m, _, _)| *m).collect();
        if distinct_mods.len() <= 1 {
            for (_, orig_name, source_path) in group {
                link_or_copy(&source_path, &stage_root.join(orig_name))?;
            }
        } else {
            group.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()))
            });
            let max_mod = sources.len().saturating_sub(1);
            let mut prev_mod: Option<usize> = None;
            let mut rank: usize = 0;
            for (mod_idx, orig_name, source_path) in group {
                if prev_mod == Some(mod_idx) {
                    rank += 1;
                } else {
                    prev_mod = Some(mod_idx);
                    rank = 0;
                }
                let stem = orig_name
                    .get(family.len()..orig_name.len().saturating_sub(4))
                    .unwrap_or("mod");
                let inv_mod = max_mod.saturating_sub(mod_idx);
                let target_name = format!("{family}_{inv_mod:02}_{rank:03}_{stem}.mix");
                link_or_copy(&source_path, &stage_root.join(target_name))?;
            }
        }
    }

    // 6. Stage merged `strings*.ini`.
    for (_, (orig_name, paths)) in strings_by_tag {
        if paths.len() == 1 {
            link_or_copy(&paths[0], &stage_root.join(&orig_name))?;
        } else {
            let merged = merge_strings_inis(&paths)?;
            write_staged_bytes(stage_root, &orig_name, &merged)?;
        }
    }

    // 7. Stage merged `veraui.ini`.
    match veraui_sources.as_slice() {
        [] => {}
        [only] => link_or_copy(only, &stage_root.join("veraui.ini"))?,
        many => {
            let merged = merge_generic_inis(many)?;
            write_staged_bytes(stage_root, "veraui.ini", &merged)?;
        }
    }

    // 8. Stage pure map-addition INIs.
    if any_pure_additions && !pure_addition_files.is_empty() {
        if all_pure_additions {
            for (mod_idx, orig_name, source_path) in pure_addition_files {
                let target_name = format!("{mod_idx:02}-{orig_name}");
                link_or_copy(&source_path, &stage_root.join(target_name))?;
            }
        } else {
            let mut manifest = MapAdditionsManifest::default();
            for (mod_idx, orig_name, source_path) in pure_addition_files {
                let rel = format!("{DIR_NAME}/additions/{mod_idx:02}-{orig_name}");
                link_or_copy(&source_path, &stage_root.join(&rel))?;
                manifest.files.push(rel);
            }
            write_staged_bytes(stage_root, ADDITIONS_MANIFEST, manifest.encode().as_bytes())?;
        }
    }

    // 9. Stage Wasm modules (`rules.wasm` and `ui.wasm`).
    let mut wasm_manifest = WasmOrderManifest::default();
    let mut rules_layer_by_mod: HashMap<usize, u8> = HashMap::new();
    for (idx, (mod_idx, _, _)) in rules_wasm_layers.iter().enumerate() {
        rules_layer_by_mod.insert(*mod_idx, idx as u8);
    }
    match rules_wasm_layers.as_slice() {
        [] => {}
        [(_, _, path)] => link_or_copy(path, &stage_root.join("rules.wasm"))?,
        many => {
            for (idx, (_, entry, path)) in many.iter().enumerate() {
                let rel = format!("{DIR_NAME}/{idx:02}-rules.wasm");
                link_or_copy(path, &stage_root.join(&rel))?;
                let mut e = entry.clone();
                e.relative_path = rel;
                e.rules_layer = None;
                wasm_manifest.rules.push(e);
            }
        }
    }
    match ui_wasm_layers.as_slice() {
        [] => {}
        [(mod_idx, entry, path)] => {
            link_or_copy(path, &stage_root.join("ui.wasm"))?;
            // Keep a [UI] manifest entry so the lone ui.wasm retains its
            // original mod storage_key and exact paired rules_layer.
            let mut e = entry.clone();
            e.relative_path = "ui.wasm".to_owned();
            e.rules_layer = rules_layer_by_mod.get(mod_idx).copied();
            wasm_manifest.ui.push(e);
        }
        many => {
            for (idx, (mod_idx, entry, path)) in many.iter().enumerate() {
                let rel = format!("{DIR_NAME}/{idx:02}-ui.wasm");
                link_or_copy(path, &stage_root.join(&rel))?;
                let mut e = entry.clone();
                e.relative_path = rel;
                e.rules_layer = rules_layer_by_mod.get(mod_idx).copied();
                wasm_manifest.ui.push(e);
            }
        }
    }
    if !wasm_manifest.rules.is_empty() || !wasm_manifest.ui.is_empty() {
        write_staged_bytes(stage_root, WASM_MANIFEST, wasm_manifest.encode().as_bytes())?;
    }

    if let Some(transport) = net_transport {
        let source = network_module.ok_or_else(|| {
            format!("[NetTransport] {} is missing from the declaring mod.", transport.module)
        })?;
        if name_index.contains_key(Path::new(&transport.module.to_ascii_lowercase())) {
            return Err(format!("[NetTransport] {} is already in use.", transport.module));
        }
        link_or_copy(&source, &stage_root.join(&transport.module))?;
    }

    // 10. Synthesize `mod.ini`.
    let unit_command_panel = sources.iter().any(|m| m.definition.unit_command_panel);
    let radar_coverage = sources.iter().any(|m| m.definition.radar_coverage);
    let requires_ares = sources.iter().any(|m| m.resources.requires_ares);
    let requires_kratos = sources.iter().any(|m| m.resources.requires_kratos);
    let requires_phobos = sources.iter().any(|m| m.resources.requires_phobos);
    let stock_archives = ArchiveNames::default();
    let mut archives = if is_ra2_stack {
        ArchiveNames::ra2()
    } else {
        ArchiveNames::default()
    };
    for source in sources {
        let a = &source.resources.archives;
        if !a.expansion_prefix.is_empty()
            && !a
                .expansion_prefix
                .eq_ignore_ascii_case(&stock_archives.expansion_prefix)
        {
            archives.expansion_prefix = a.expansion_prefix.clone();
        }
        if !a.map_prefix.is_empty()
            && !a
                .map_prefix
                .eq_ignore_ascii_case(&stock_archives.map_prefix)
        {
            archives.map_prefix = a.map_prefix.clone();
        }
        if !a.multiplayer.is_empty()
            && !a
                .multiplayer
                .eq_ignore_ascii_case(&stock_archives.multiplayer)
        {
            archives.multiplayer = a.multiplayer.clone();
        }
        if !a.theme.is_empty() && !a.theme.eq_ignore_ascii_case(&stock_archives.theme) {
            archives.theme = a.theme.clone();
        }
        if !a.movie_prefix.is_empty()
            && !a
                .movie_prefix
                .eq_ignore_ascii_case(&stock_archives.movie_prefix)
        {
            archives.movie_prefix = a.movie_prefix.clone();
        }
    }
    let has_archive_overrides = archives != stock_archives;
    let has_extension_overrides = requires_ares || requires_kratos || requires_phobos;

    let mut ini = String::new();
    ini.push_str("[Mod]\n");
    ini.push_str(&format!("Name={}\n", compose_title(sources)));
    if unit_command_panel || radar_coverage {
        ini.push_str("\n[HUD]\n");
        if unit_command_panel {
            ini.push_str("UnitCommandPanel=yes\n");
        }
        if radar_coverage {
            ini.push_str("RadarCoverage=yes\n");
        }
    }

    let write_loading = emit_files_section || has_archive_overrides || has_extension_overrides;
    if write_loading {
        if emit_files_section {
            ini.push_str("\n[Files]\n");
            for slot in CORE_SLOTS {
                if let Some(value) = (slot.get)(&merged_files) {
                    ini.push_str(&format!("{}={value}\n", slot.ini_key));
                }
            }
            if let Some(suffix) = merged_files.theater_suffix.as_deref() {
                ini.push_str(&format!("TheaterSuffix={suffix}\n"));
            }
        }
        if has_archive_overrides {
            ini.push_str("\n[Archives]\n");
            if !archives.expansion_prefix.is_empty() {
                ini.push_str(&format!("ExpansionPrefix={}\n", archives.expansion_prefix));
            }
            if !archives.map_prefix.is_empty() {
                ini.push_str(&format!("MapPrefix={}\n", archives.map_prefix));
            }
            if !archives.multiplayer.is_empty() {
                ini.push_str(&format!("Multiplayer={}\n", archives.multiplayer));
            }
            if !archives.theme.is_empty() {
                ini.push_str(&format!("Theme={}\n", archives.theme));
            }
            if !archives.movie_prefix.is_empty() {
                ini.push_str(&format!("MoviePrefix={}\n", archives.movie_prefix));
            }
        }
        if has_extension_overrides {
            ini.push_str("\n[Extensions]\n");
            if requires_ares {
                ini.push_str("Ares=yes\n");
            }
            if requires_kratos {
                ini.push_str("Kratos=yes\n");
            }
            if requires_phobos {
                ini.push_str("Phobos=yes\n");
            }
        }
    }
    if let Some(transport) = net_transport {
        ini.push_str("\n[NetTransport]\n");
        ini.push_str(&format!("Module={}\n", transport.module));
        ini.push_str(&format!("Name={}\n", transport.name));
        if let Some(prefix) = &transport.address_prefix {
            ini.push_str(&format!("AddressPrefix={prefix}\n"));
        }
    }

    write_staged_bytes(stage_root, "mod.ini", ini.as_bytes())
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn network_module_belongs_to_the_declaring_mod_in_either_order() {
        let root = tempfile::tempdir().unwrap();
        let manifest = b"[NetTransport]\nModule=net.wasm\nName=Network mod\n";
        write(root.path(), "Network/mod.ini", manifest);
        write(root.path(), "Network/Net.WASM", b"declared");
        write(root.path(), "Network/src/notes.txt", b"not a game file");
        write(root.path(), "Art/tank.shp", b"art");
        let compose = |order: [&str; 2]| {
            compose_in(root.path(), &order.map(String::from), MediaArchiveMode::STOCK_DIGITAL)
        };
        let orders = [["Network", "Art"], ["Art", "Network"]];
        for order in orders {
            let active = compose(order).unwrap();
            assert_eq!(std::fs::read(active.dir.join("net.wasm")).unwrap(), b"declared");
            assert!(!active.dir.join("src").exists());
        }
        write(root.path(), "Art/NET.wasm", b"unrelated");
        for order in orders {
            assert!(compose(order).unwrap_err().contains("[NetTransport]"));
        }
        // A mod can supply gameplay files and a network module together.
        write(root.path(), "Network/rulesmd.ini", b"[General]\n");
        for order in orders {
            assert!(compose(order).unwrap_err().contains("[NetTransport]"));
        }
        write(root.path(), "Extra/extra.shp", b"art");
        for order in [["Extra", "Network"], ["Network", "Extra"]] {
            let active = compose(order).unwrap();
            assert_eq!(std::fs::read(active.dir.join("net.wasm")).unwrap(), b"declared");
            assert!(active.dir.join("rulesmd.ini").is_file());
        }
        write(root.path(), "Missing/mod.ini", manifest);
        assert!(compose(["Missing", "Extra"]).unwrap_err().contains("missing"));
        assert!(compose(["Missing", "Art"]).unwrap_err().contains("[NetTransport]"));
        assert!(compose(["Missing", "Network"]).unwrap_err().contains("Multiple"));
        assert_eq!(std::fs::read(root.path().join("Art/NET.wasm")).unwrap(), b"unrelated");
    }

    #[test]
    fn a_custom_network_module_needs_one_unambiguous_file() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "Network/mod.ini", b"[NetTransport]\nModule=bridge.wasm\nName=Bridge\n");
        write(root.path(), "Network/BRIDGE.wasm", b"module");
        write(root.path(), "Base/ui.wasm", b"interface");
        let compose = || compose_in(
            root.path(),
            &["Base".into(), "Network".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        );
        let active = compose().unwrap();
        assert_eq!(std::fs::read(active.dir.join("bridge.wasm")).unwrap(), b"module");
        assert_eq!(std::fs::read(active.dir.join("ui.wasm")).unwrap(), b"interface");
        // Only a case-sensitive filesystem can hold both spellings at once.
        if !root.path().join("Network/bridge.wasm").exists() {
            write(root.path(), "Network/bridge.wasm", b"second");
            assert!(compose().unwrap_err().contains("[NetTransport]"));
        }
    }

    #[test]
    fn ordered_loose_file_override_and_union() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "Alpha/shared.shp", b"alpha");
        write(root.path(), "Alpha/only_a.shp", b"a");
        write(root.path(), "Beta/SHARED.shp", b"beta");
        write(root.path(), "Beta/only_b.shp", b"b");

        let active = compose_in(
            root.path(),
            &["Alpha".into(), "Beta".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        assert_eq!(std::fs::read(active.dir.join("SHARED.shp")).unwrap(), b"beta");
        assert_eq!(std::fs::read(active.dir.join("only_a.shp")).unwrap(), b"a");
        assert_eq!(std::fs::read(active.dir.join("only_b.shp")).unwrap(), b"b");
        assert!(active.folder.starts_with("multimod:"));
    }

    #[test]
    fn mod_ini_merges_flags_and_enforces_needs() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "A/mod.ini",
            b"[Mod]\nName=Mod A\n[HUD]\nUnitCommandPanel=yes\n[Extensions]\nAres=yes\n",
        );
        write(
            root.path(),
            "B/mod.ini",
            b"[Mod]\nName=Mod B\n[HUD]\nRadarCoverage=yes\n[Extensions]\nPhobos=yes\n",
        );
        let active = compose_in(
            root.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        assert_eq!(active.title, "Mod A + Mod B");
        let manifest = std::fs::read_to_string(active.dir.join("mod.ini")).unwrap();
        assert!(manifest.contains("UnitCommandPanel=yes"));
        assert!(manifest.contains("RadarCoverage=yes"));
        assert!(manifest.contains("Ares=yes"));
        assert!(manifest.contains("Phobos=yes"));

        write(root.path(), "Future/mod.ini", b"[Mod]\nName=Future\nNeeds=99.0.0\n");
        let err = compose_in(
            root.path(),
            &["A".into(), "Future".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap_err();
        assert!(err.contains("99.0.0"), "{err}");
    }

    #[test]
    fn core_ini_chaining_preserves_order_and_normalizes_mixed_dialects() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "Ext/mod.ini",
            b"[Mod]\nName=Ext\n[Files]\nRules=tc-rules.ini\n",
        );
        write(
            root.path(),
            "Ext/tc-rules.ini",
            b"[$Include]\n1=rulesmd.ini\n2=ext-delta.ini\n",
        );
        write(
            root.path(),
            "AresMod/rulesmd.ini",
            b"[#include]\n1=ares-delta.ini\n",
        );

        let active = compose_in(
            root.path(),
            &["Ext".into(), "AresMod".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let wrapper = std::fs::read_to_string(active.dir.join("mm-rules.ini")).unwrap();
        assert_eq!(
            wrapper,
            "[$Include]\n1=rulesmd.ini\n2=tc-rules.ini\n3=mm-01-rules.ini\n"
        );
        let staged_ares = std::fs::read_to_string(active.dir.join("mm-01-rules.ini")).unwrap();
        assert!(staged_ares.contains("[$Include]"));
        assert!(!staged_ares.contains("[#include]"));
        assert!(!active.dir.join("rulesmd.ini").exists());
    }

    #[test]
    fn strings_and_veraui_merge_in_order() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "A/strings.ini",
            b"[Strings]\nNAME:E1=Base GI\nNAME:MTNK=Base Tank\n",
        );
        write(
            root.path(),
            "B/strings.ini",
            b"[Strings]\nname:e1=Override GI\nNAME:HTNK=Heavy\n",
        );
        write(root.path(), "A/veraui.ini", b"[Sidebar]\nEdge=left\nCols=2\n");
        write(root.path(), "B/veraui.ini", b"[Sidebar]\nCols=3\n");

        let active = compose_in(
            root.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let strings = std::fs::read_to_string(active.dir.join("strings.ini")).unwrap();
        assert!(strings.contains("NAME:E1=Override GI"));
        assert!(strings.contains("NAME:MTNK=Base Tank"));
        assert!(strings.contains("NAME:HTNK=Heavy"));
        let ui = std::fs::read_to_string(active.dir.join("veraui.ini")).unwrap();
        assert!(ui.contains("Edge=left"));
        assert!(ui.contains("Cols=3"));
    }

    #[test]
    fn colliding_expansion_mix_archives_reslot_preserving_order() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "A/expandmd99.mix", b"mix-a");
        write(root.path(), "B/expandmd99.mix", b"mix-b");

        let active = compose_in(
            root.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        assert_eq!(std::fs::read(active.dir.join("expandmd98.mix")).unwrap(), b"mix-a");
        assert_eq!(std::fs::read(active.dir.join("expandmd99.mix")).unwrap(), b"mix-b");
    }

    #[test]
    fn mixed_full_mod_and_pure_map_addition_emits_manifest() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "Full/rulesmd.ini", b"[General]\nName=Full\n");
        write(root.path(), "AI/stronger.ini", b"[TeamTypes]\nT1=1\n");

        let active = compose_in(
            root.path(),
            &["Full".into(), "AI".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let manifest = MapAdditionsManifest::read_from_mod_dir(&active.dir)
            .unwrap()
            .expect("manifest expected");
        assert_eq!(manifest.files, vec!["vera-multimod/additions/01-stronger.ini"]);
        assert!(active.dir.join("vera-multimod/additions/01-stronger.ini").exists());
    }

    #[test]
    fn wasm_modules_stage_to_manifest_and_digest_tracks_order() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "A/rules.wasm", b"wasm-a");
        write(root.path(), "B/rules.wasm", b"wasm-b");

        let ab = compose_in(
            root.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let ba = compose_in(
            root.path(),
            &["B".into(), "A".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();

        assert!(!ab.dir.join("rules.wasm").exists());
        let manifest = WasmOrderManifest::read_from_mod_dir(&ab.dir)
            .unwrap()
            .expect("wasm manifest expected");
        assert_eq!(manifest.rules.len(), 2);
        assert_eq!(manifest.rules[0].relative_path, "vera-multimod/00-rules.wasm");
        assert_eq!(manifest.rules[1].relative_path, "vera-multimod/01-rules.wasm");

        let digest_ab = crate::app::mod_files::read_for_match(&ab.dir)
            .unwrap()
            .found
            .digest();
        let digest_ba = crate::app::mod_files::read_for_match(&ba.dir)
            .unwrap()
            .found
            .digest();
        assert_ne!(digest_ab, digest_ba);
    }

    #[test]
    fn client_install_can_layer_addons_and_preserves_catalog_while_refusing_two_clients() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "ClientMod/Resources/ClientDefinitions.ini",
            b"[Settings]\n",
        );
        write(root.path(), "ClientMod/INI/MPMaps.ini", b"[MultiMaps]\n");
        write(
            root.path(),
            "CustomRules/mod.ini",
            b"[Mod]\nName=Custom\n[Files]\nRules=custom-rules.ini\n[Extensions]\nAres=yes\nPhobos=yes\n",
        );
        write(
            root.path(),
            "CustomRules/custom-rules.ini",
            b"[$Include]\n1=rulesmd.ini\n2=delta.ini\n",
        );
        write(root.path(), "CustomRules/delta.ini", b"[General]\n");

        let active = compose_in(
            root.path(),
            &["ClientMod".into(), "CustomRules".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let (resources, ares, _, phobos) = crate::app::mods::resources_for(
            Some(&active),
            &IniRootConfig::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        )
        .unwrap();
        assert!(resources.client_install.is_some());
        assert_eq!(ares, crate::util::ares_launch::AresSetting::On);
        assert_eq!(phobos, crate::util::phobos_launch::PhobosSetting::On);
        assert_eq!(resources.ini.rules.as_deref(), Some("custom-rules.ini"));

        // Verify strip_include_target removes stock self-includes when layering
        // onto a custom ClientInstall base root (such as Mental Omega's rulesmo.ini).
        let stripped = strip_include_target(
            b"[$Include]\r\n1=rulesmd.ini ; base\r\n2=dogs-of-war-rules.ini\r\n",
            "rulesmd.ini",
        );
        let stripped_str = std::str::from_utf8(&stripped).unwrap();
        assert!(!stripped_str.contains("rulesmd.ini"), "{stripped_str}");
        assert!(stripped_str.contains("2=dogs-of-war-rules.ini"), "{stripped_str}");

        // UTF-8 BOM-prefixed INIs must still strip stock self-includes for both
        // [$Include] and [#include], and normalize BOM-prefixed [#include].
        let bom_phobos = strip_include_target(
            b"\xEF\xBB\xBF[$Include]\r\n1=rulesmd.ini\r\n2=addon-delta.ini\r\n",
            "rulesmd.ini",
        );
        let bom_phobos_str = std::str::from_utf8(&bom_phobos).unwrap();
        assert!(!bom_phobos_str.contains("rulesmd.ini"), "{bom_phobos_str}");
        assert!(bom_phobos_str.contains("2=addon-delta.ini"), "{bom_phobos_str}");

        let bom_ares = strip_include_target(
            b"\xEF\xBB\xBF[#include]\n1=rulesmd.ini\n2=addon-delta.ini\n",
            "rulesmd.ini",
        );
        let bom_ares_str = std::str::from_utf8(&bom_ares).unwrap();
        assert!(!bom_ares_str.contains("rulesmd.ini"), "{bom_ares_str}");
        assert!(bom_ares_str.contains("2=addon-delta.ini"), "{bom_ares_str}");

        let bom_norm = normalize_ares_includes_to_phobos(b"\xEF\xBB\xBF[#include]\r\n1=sub.ini\r\n");
        let bom_norm_str = std::str::from_utf8(&bom_norm).unwrap();
        assert!(bom_norm_str.contains("[$Include]"), "{bom_norm_str}");
        assert!(!bom_norm_str.contains("[#include]"), "{bom_norm_str}");

        // Loose custom base root (e.g. rulesmo.ini loose on disk) must stage
        // directly as `rulesmo.ini` without renaming or duplicating in either
        // [ClientMod, Addon] or [Addon, ClientMod] order.
        for client_first in [true, false] {
            let loose = tempfile::tempdir().unwrap();
            let stage = tempfile::tempdir().unwrap();
            write(loose.path(), "ClientMod/rulesmo.ini", b"[General]\nName=MO\n");
            write(
                loose.path(),
                "Addon/addon-rules.ini",
                b"\xEF\xBB\xBF[$Include]\n1=rulesmd.ini\n2=delta.ini\n",
            );
            write(loose.path(), "Addon/delta.ini", b"[General]\nExtra=yes\n");

            let client_dir = ModFolder::loose(loose.path().join("ClientMod"));
            let mut client_res = ResourceConfig::from_ini(IniRootConfig::default());
            client_res.ini.profile = IniProfile::Custom;
            client_res.ini.rules = Some("rulesmo.ini".into());
            let client_src = SourceMod {
                folder: "ClientMod".into(),
                title: "ClientMod".into(),
                dir: client_dir,
                definition: ModDefinition::default(),
                resources: client_res,
                is_classic_ra2: false,
                has_client_install: true,
                pure_additions: false,
            };

            let addon_dir = ModFolder::loose(loose.path().join("Addon"));
            let addon_def =
                ModDefinition::parse("[Mod]\nName=Addon\n[Files]\nRules=addon-rules.ini\n")
                    .unwrap();
            let addon_res = addon_def.resources(&IniRootConfig::default());
            let addon_src = SourceMod {
                folder: "Addon".into(),
                title: "Addon".into(),
                dir: addon_dir,
                definition: addon_def,
                resources: addon_res,
                is_classic_ra2: false,
                has_client_install: false,
                pure_additions: false,
            };

            let sources = if client_first {
                vec![client_src, addon_src]
            } else {
                vec![addon_src, client_src]
            };
            stage_stack(&sources, stage.path(), false, "expandmd").unwrap();

            assert!(
                stage.path().join("rulesmo.ini").is_file(),
                "client_first={client_first}: rulesmo.ini must exist at root"
            );
            assert!(!stage.path().join("mm-00-rules.ini").exists());
            assert!(!stage.path().join("mm-01-rules.ini").exists());
            let wrapper = std::fs::read_to_string(stage.path().join("mm-rules.ini")).unwrap();
            assert_eq!(wrapper, "[$Include]\n1=rulesmo.ini\n2=addon-rules.ini\n");
            let addon_staged =
                std::fs::read_to_string(stage.path().join("addon-rules.ini")).unwrap();
            assert!(!addon_staged.contains("rulesmd.ini"), "{addon_staged}");
            assert!(addon_staged.contains("2=delta.ini"), "{addon_staged}");
        }

        // Custom archive prefixes (like Mental Omega's expandmo/mapsmo/multimo.mix)
        // must NOT be overwritten back to stock defaults by later addons.
        let arch = tempfile::tempdir().unwrap();
        write(
            arch.path(),
            "BaseCustom/mod.ini",
            b"[Mod]\nName=MO\n[Archives]\nExpansionPrefix=expandmo\nMapPrefix=mapsmo\nMultiplayer=multimo.mix\nMoviePrefix=movmo\n",
        );
        write(arch.path(), "BaseCustom/expandmo99.mix", b"mo99");
        write(
            arch.path(),
            "Addon/mod.ini",
            b"[Mod]\nName=Addon\n[Files]\nRules=addon.ini\n",
        );
        write(arch.path(), "Addon/addon.ini", b"[General]\n");
        write(arch.path(), "Addon/expandmd02.mix", b"addon02");
        let combined = compose_in(
            arch.path(),
            &["BaseCustom".into(), "Addon".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let (arch_res, _, _, _) = crate::app::mods::resources_for(
            Some(&combined),
            &IniRootConfig::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        )
        .unwrap();
        assert_eq!(arch_res.archives.expansion_prefix, "expandmo");
        assert_eq!(arch_res.archives.map_prefix, "mapsmo");
        assert_eq!(arch_res.archives.multiplayer, "multimo.mix");
        assert_eq!(arch_res.archives.movie_prefix, "movmo");
        // Addon's expandmd02.mix re-slotted under expandmo with strictly higher
        // slot than BaseCustom's expandmo99.mix (02 > 01).
        assert_eq!(std::fs::read(combined.dir.join("expandmo02.mix")).unwrap(), b"addon02");
        assert_eq!(std::fs::read(combined.dir.join("expandmo01.mix")).unwrap(), b"mo99");

        // Two ClientInstall mods are still refused.
        write(
            root.path(),
            "ClientMod2/Resources/ClientDefinitions.ini",
            b"[Settings]\n",
        );
        write(root.path(), "ClientMod2/INI/MPMaps.ini", b"[MultiMaps]\n");
        let err = compose_in(
            root.path(),
            &["ClientMod".into(), "ClientMod2".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap_err();
        assert!(err.contains("ClientDefinitions.ini"), "{err}");
    }

    #[test]
    fn critic_regressions_wildcard_order_lone_ui_storage_nested_ares_and_title_sanitize() {
        // 1. Wildcard MIX rename puts later mod alphabetically first (first-match-wins).
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "Bad;Title/ecache99.mix", b"a");
        write(root.path(), "B/ecache99.mix", b"b");
        write(root.path(), "B/ui.wasm", b"ui-b");
        let active = compose_in(
            root.path(),
            &["Bad;Title".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        assert!(active.dir.join("ecache_00_000_99.mix").exists());
        assert_eq!(std::fs::read(active.dir.join("ecache_00_000_99.mix")).unwrap(), b"b");
        assert!(active.dir.join("ecache_01_000_99.mix").exists());
        assert_eq!(std::fs::read(active.dir.join("ecache_01_000_99.mix")).unwrap(), b"a");
        // Lone ui.wasm in a 2-mod stack keeps its original storage key and None rules_layer.
        let manifest = WasmOrderManifest::read_from_mod_dir(&active.dir)
            .unwrap()
            .expect("ui manifest");
        assert_eq!(manifest.ui.len(), 1);
        assert_eq!(manifest.ui[0].relative_path, "ui.wasm");
        assert_eq!(manifest.ui[0].storage_key, "B");
        assert_eq!(manifest.ui[0].rules_layer, None);
        // Semicolon in folder name is sanitized so mod.ini does not truncate Name=.
        let mod_ini = std::fs::read_to_string(active.dir.join("mod.ini")).unwrap();
        assert!(mod_ini.contains("Name=Bad,Title + B"), "{mod_ini}");

        // 2. Non-UTF-8 strings.ini fails cleanly instead of corrupting bytes.
        let bad = tempfile::tempdir().unwrap();
        write(bad.path(), "A/strings.ini", b"[Strings]\nX=\xff\xfe\n");
        write(bad.path(), "B/strings.ini", b"[Strings]\nY=ok\n");
        let err = compose_in(
            bad.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap_err();
        assert!(err.contains("UTF-8"), "{err}");

        // 3. Nested [#include] in Ares mod is normalized when mixed with [$Include].
        let mixed = tempfile::tempdir().unwrap();
        write(
            mixed.path(),
            "PhobosMod/mod.ini",
            b"[Mod]\nName=P\n[Files]\nRules=p.ini\n",
        );
        write(mixed.path(), "PhobosMod/p.ini", b"[$Include]\n1=rulesmd.ini\n");
        write(mixed.path(), "AresMod/rulesmd.ini", b"[#include]\n1=sub.ini\n");
        write(mixed.path(), "AresMod/sub.ini", b"[#include]\n1=leaf.ini\n");
        write(mixed.path(), "AresMod/leaf.ini", b"[General]\n");
        let m = compose_in(
            mixed.path(),
            &["PhobosMod".into(), "AresMod".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let sub = std::fs::read_to_string(m.dir.join("sub.ini")).unwrap();
        assert!(sub.contains("[$Include]"));
        assert!(!sub.contains("[#include]"));

        // 4. ClientInstall + non-ClientInstall [Extensions] mod succeeds and preserves ClientInstall.
        let ext = tempfile::tempdir().unwrap();
        write(
            ext.path(),
            "ClientMod/Resources/ClientDefinitions.ini",
            b"[Settings]\n",
        );
        write(ext.path(), "ClientMod/INI/MPMaps.ini", b"[MultiMaps]\n");
        write(
            ext.path(),
            "AresExt/mod.ini",
            b"[Mod]\nName=AresExt\n[Extensions]\nAres=yes\n",
        );
        let combined = compose_in(
            ext.path(),
            &["ClientMod".into(), "AresExt".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let (res, ares, _, _) = crate::app::mods::resources_for(
            Some(&combined),
            &IniRootConfig::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        )
        .unwrap();
        assert!(res.client_install.is_some());
        assert_eq!(ares, crate::util::ares_launch::AresSetting::On);
    }

    #[test]
    fn wasm_rules_layer_pairing_wildcard_family_order_and_step1_not_clobbered_by_step3() {
        // 1. Asymmetric rules.wasm / ui.wasm pairing:
        // Mod A (rules only) + Mod B (rules + ui) -> B's ui pairs with rules_layer=Some(1).
        let asym = tempfile::tempdir().unwrap();
        write(asym.path(), "A/rules.wasm", b"rules-a");
        write(asym.path(), "B/rules.wasm", b"rules-b");
        write(asym.path(), "B/ui.wasm", b"ui-b");
        let ab = compose_in(
            asym.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let m = WasmOrderManifest::read_from_mod_dir(&ab.dir)
            .unwrap()
            .expect("wasm manifest");
        assert_eq!(m.ui.len(), 1);
        assert_eq!(m.ui[0].rules_layer, Some(1));

        // Mod A (ui only) + Mod B (rules only) -> A's ui pairs with rules_layer=None.
        let cross = tempfile::tempdir().unwrap();
        write(cross.path(), "A/ui.wasm", b"ui-a");
        write(cross.path(), "B/rules.wasm", b"rules-b");
        let ab = compose_in(
            cross.path(),
            &["A".into(), "B".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let m = WasmOrderManifest::read_from_mod_dir(&ab.dir)
            .unwrap()
            .expect("wasm manifest");
        assert_eq!(m.ui.len(), 1);
        assert_eq!(m.ui[0].rules_layer, None);

        // 2. Non-colliding + mixed ecache*/elocal* family ordering:
        // Mod 0: ecache01.mix + ecache99.mix + elocal01.mix
        // Mod 1: ecache01.mix + elocal99.mix
        // Mod 1's archives MUST sort alphabetically before all of Mod 0's in each family,
        // while Mod 0's ecache01 still precedes Mod 0's ecache99.
        let wc = tempfile::tempdir().unwrap();
        write(wc.path(), "M0/ecache01.mix", b"m0-01");
        write(wc.path(), "M0/ecache99.mix", b"m0-99");
        write(wc.path(), "M0/elocal01.mix", b"m0-el01");
        write(wc.path(), "M1/ecache01.mix", b"m1-01");
        write(wc.path(), "M1/elocal99.mix", b"m1-el99");
        let active = compose_in(
            wc.path(),
            &["M0".into(), "M1".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&*active.dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("ecache") || n.starts_with("elocal"))
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "ecache_00_000_01.mix",
                "ecache_01_000_01.mix",
                "ecache_01_001_99.mix",
                "elocal_00_000_99.mix",
                "elocal_01_000_01.mix",
            ]
        );
        assert_eq!(std::fs::read(active.dir.join("ecache_00_000_01.mix")).unwrap(), b"m1-01");
        assert_eq!(std::fs::read(active.dir.join("ecache_01_000_01.mix")).unwrap(), b"m0-01");
        assert_eq!(std::fs::read(active.dir.join("ecache_01_001_99.mix")).unwrap(), b"m0-99");
        assert_eq!(std::fs::read(active.dir.join("elocal_00_000_99.mix")).unwrap(), b"m1-el99");
        assert_eq!(std::fs::read(active.dir.join("elocal_01_000_01.mix")).unwrap(), b"m0-el01");

        // 3. Deferred Step 1 writes prevent earlier mod's loose SUB.INI from clobbering
        // Mod 1's normalized Ares nested include `sub.ini` (and leave no duplicate casing).
        let def = tempfile::tempdir().unwrap();
        write(
            def.path(),
            "PhobosMod/mod.ini",
            b"[Mod]\nName=P\n[Files]\nRules=p.ini\n",
        );
        write(def.path(), "PhobosMod/p.ini", b"[$Include]\n1=rulesmd.ini\n");
        write(def.path(), "PhobosMod/SUB.INI", b"[#include]\n1=stale.ini\n");
        write(def.path(), "AresMod/rulesmd.ini", b"[#include]\n1=sub.ini\n");
        write(def.path(), "AresMod/sub.ini", b"[#include]\n1=leaf.ini\n");
        write(def.path(), "AresMod/leaf.ini", b"[General]\n");
        let staged = compose_in(
            def.path(),
            &["PhobosMod".into(), "AresMod".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let sub_entries: Vec<String> = std::fs::read_dir(&*staged.dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.eq_ignore_ascii_case("sub.ini"))
            .collect();
        assert_eq!(sub_entries, vec!["sub.ini"]);
        let sub_text = std::fs::read_to_string(staged.dir.join("sub.ini")).unwrap();
        assert!(sub_text.contains("[$Include]"), "{sub_text}");
        assert!(sub_text.contains("1=leaf.ini"), "{sub_text}");
        assert!(!sub_text.contains("stale.ini"), "{sub_text}");
    }

    #[test]
    fn staging_never_changes_the_players_own_mod_files() {
        let mods = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 6] = [
            ("First/mod.ini", b"[Mod]\nName=F\n[Files]\nRules=f.ini\n"),
            ("First/f.ini", b"[$Include]\n1=rulesmd.ini\n"),
            ("First/sub.ini", b"[General]\nMine=yes\n"),
            ("Second/rulesmd.ini", b"[#include]\n1=sub.ini\n"),
            // Linked into the stage first, then replaced by its own rewritten
            // text.
            ("Second/sub.ini", b"[#include]\n1=leaf.ini\n"),
            ("Second/leaf.ini", b"[General]\n"),
        ];
        for (rel, bytes) in files {
            write(mods.path(), rel, bytes);
        }
        let staged = compose_in(
            mods.path(),
            &["First".into(), "Second".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let sub = std::fs::read_to_string(staged.dir.join("sub.ini")).unwrap();
        assert!(sub.contains("1=leaf.ini"), "{sub}");
        for (rel, bytes) in files {
            assert_eq!(std::fs::read(mods.path().join(rel)).unwrap(), bytes, "{rel}");
        }
    }

    #[test]
    fn ares_only_stacks_load_everywhere_and_keep_local_encodings() {
        let mods = tempfile::tempdir().unwrap();
        write(mods.path(), "Plain/rulesmd.ini", b"[General]\nA=1\n");
        write(
            mods.path(),
            "Ares/rulesmd.ini",
            b"[#include]\r\n1=sub.ini\r\n[E1]\r\nName=\xB6\xAF\xD4\xB1\r\n",
        );
        write(mods.path(), "Ares/sub.ini", b"[General]\nB=2\n");
        let staged = compose_in(
            mods.path(),
            &["Plain".into(), "Ares".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let wrapper = std::fs::read_to_string(staged.dir.join("mm-rules.ini")).unwrap();
        assert!(wrapper.starts_with("[$Include]\n"), "{wrapper}");
        assert_eq!(
            std::fs::read(staged.dir.join("mm-01-rules.ini")).unwrap(),
            b"[$Include]\r\n1=sub.ini\r\n[E1]\r\nName=\xB6\xAF\xD4\xB1\r\n"
        );
        let both = b"[$Include]\n1=a.ini\n[#include]\n1=b.ini\n";
        assert!(!uses_ares_includes(both));
    }

    #[test]
    fn a_red_alert_2_stack_names_red_alert_2s_files() {
        let mods = tempfile::tempdir().unwrap();
        write(mods.path(), "One/rules.ini", b"[General]\nA=1\n");
        write(mods.path(), "Two/art.ini", b"[GI]\nCameo=GIICON\n");
        let staged = compose_in(
            mods.path(),
            &["One".into(), "Two".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let ini = std::fs::read_to_string(staged.dir.join("mod.ini")).unwrap();
        for line in [
            "Rules=rules.ini\n",
            "Art=art.ini\n",
            "AI=ai.ini\n",
            "Modes=mpmodes.ini\n",
            "MapCatalog=missions.pkt\n",
        ] {
            assert!(ini.contains(line), "{line} missing in {ini}");
        }
    }

    #[test]
    fn map_lists_merge_and_a_theater_suffix_survives() {
        let mods = tempfile::tempdir().unwrap();
        write(
            mods.path(),
            "One/missionsmd.pkt",
            b"[MultiMaps]\n1=ALPHA\n2=SHARED\n[ALPHA]\nMinPlayers=2\n[SHARED]\nMinPlayers=2\n",
        );
        write(
            mods.path(),
            "One/mod.ini",
            b"[Mod]\nName=One\n[Files]\nTheaterSuffix=one\n",
        );
        write(
            mods.path(),
            "Two/missionsmd.pkt",
            b"[MultiMaps]\r\n1=BRAVO\r\n2=shared\r\n[BRAVO]\r\nMinPlayers=4\r\n[shared]\r\nMinPlayers=3\r\n",
        );
        let staged = compose_in(
            mods.path(),
            &["One".into(), "Two".into()],
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(staged.dir.join("mm-mapcatalog.pkt")).unwrap(),
            "[MultiMaps]\n1=ALPHA\n2=SHARED\n3=BRAVO\n\n[ALPHA]\nMinPlayers=2\n\n\
             [SHARED]\nMinPlayers=3\n\n[BRAVO]\nMinPlayers=4\n"
        );
        let ini = std::fs::read_to_string(staged.dir.join("mod.ini")).unwrap();
        assert!(ini.contains("MapCatalog=mm-mapcatalog.pkt\n"), "{ini}");
        assert!(ini.contains("TheaterSuffix=one\n"), "{ini}");
    }
}
