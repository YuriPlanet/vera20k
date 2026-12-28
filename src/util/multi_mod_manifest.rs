//! Shared manifest contract for ephemeral composite Multi-Mod stacks.
//!
//! Files live under the non-dot folder [`DIR_NAME`] inside a staged
//! `ModFolder::Prepared` directory so `app::mod_files::FileList::scan`
//! automatically hashes every staged Wasm binary and manifest in load order
//! for multiplayer rules agreement.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::BTreeMap;
use std::path::{Component, Path};

use crate::util::file_system as fs;
use crate::util::sha256::Sha256;

/// Maximum number of mods allowed in one Multi-Mod stack.
pub const MAX_MOD_LAYERS: usize = 32;

/// Non-dot staging subfolder inside `ModFolder::Prepared`.
pub const DIR_NAME: &str = "vera-multimod";

/// Ordered manifest of staged `rules.wasm` and `ui.wasm` layers.
pub const WASM_MANIFEST: &str = "vera-multimod/wasm-order.ini";

/// Ordered manifest of staged pure map-addition INI files.
pub const ADDITIONS_MANIFEST: &str = "vera-multimod/map-additions.ini";

/// Prefix used for composite `ActiveMod::folder` keys.
pub const COMPOSITE_KEY_PREFIX: &str = "multimod:";

/// One Wasm layer recorded in [`WASM_MANIFEST`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmLayerEntry {
    pub relative_path: String,
    pub label: String,
    pub storage_key: String,
    /// Optional index into `[Rules]` (`0..MAX_MOD_LAYERS`) for a `[UI]` entry
    /// paired with the same source mod's `rules.wasm`. `None` when that mod
    /// ships no `rules.wasm` (or for `[Rules]` entries themselves).
    pub rules_layer: Option<u8>,
}

/// Ordered `rules.wasm` and `ui.wasm` layers inside a composite mod folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WasmOrderManifest {
    pub rules: Vec<WasmLayerEntry>,
    pub ui: Vec<WasmLayerEntry>,
}

/// Ordered pure map-addition INI files inside a composite mod folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapAdditionsManifest {
    pub files: Vec<String>,
}

/// Deterministic, order-sensitive key for a 2+ mod stack.
///
/// Format: `multimod:<16-lowercase-hex-sha256>` over ASCII-lowercased ordered
/// folder names separated by `\0`. Always short and safe for `mod-start.txt`,
/// Play Profiles, and `MapPreviews`.
pub fn composite_folder_key(folders: &[String]) -> String {
    let mut hasher = Sha256::new();
    for (index, folder) in folders.iter().enumerate() {
        if index > 0 {
            hasher.update(b"\0");
        }
        hasher.update(folder.to_ascii_lowercase().as_bytes());
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(COMPOSITE_KEY_PREFIX.len() + 16);
    out.push_str(COMPOSITE_KEY_PREFIX);
    for &byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn validate_relative_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains(['\0', '\r', '\n', '\\']) || path.starts_with('/') {
        return Err(format!("invalid multi-mod manifest path: {path:?}"));
    }
    let p = Path::new(path);
    if p.is_absolute() {
        return Err(format!("absolute path in multi-mod manifest: {path:?}"));
    }
    for component in p.components() {
        match component {
            Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "disallowed path component in multi-mod manifest: {path:?}"
                ));
            }
        }
    }
    Ok(())
}

fn encode_value(value: &str) -> String {
    let clean: String = value
        .chars()
        .filter(|c| !matches!(c, '\0' | '\r' | '\n'))
        .collect();
    if clean.contains([';', '"']) || clean.trim() != clean {
        let escaped = clean.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        clean
    }
}

fn decode_value(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let value = if let Some(inner) = trimmed.strip_prefix('"') {
        let Some(content) = inner.strip_suffix('"') else {
            return Err(format!("unterminated quote in multi-mod manifest: {raw:?}"));
        };
        let mut out = String::with_capacity(content.len());
        let mut chars = content.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => {
                        return Err(format!(
                            "dangling escape in multi-mod manifest: {raw:?}"
                        ));
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        trimmed
            .split(';')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_owned()
    };
    if value.contains('\0') {
        return Err("NUL byte in multi-mod manifest value".to_owned());
    }
    Ok(value)
}

fn push_layer_section(out: &mut String, name: &str, layers: &[WasmLayerEntry]) {
    out.push('[');
    out.push_str(name);
    out.push_str("]\n");
    for (idx, layer) in layers.iter().enumerate() {
        use std::fmt::Write as _;
        let _ = writeln!(out, "{idx}.Path={}", encode_value(&layer.relative_path));
        let _ = writeln!(out, "{idx}.Label={}", encode_value(&layer.label));
        let _ = writeln!(out, "{idx}.Storage={}", encode_value(&layer.storage_key));
        if let Some(rules_layer) = layer.rules_layer {
            let _ = writeln!(out, "{idx}.RulesLayer={rules_layer}");
        }
    }
    out.push('\n');
}

#[derive(Default)]
struct PartialLayer {
    path: Option<String>,
    label: Option<String>,
    storage: Option<String>,
    rules_layer: Option<u8>,
}

fn finalize_layers(
    section_name: &str,
    map: BTreeMap<usize, PartialLayer>,
) -> Result<Vec<WasmLayerEntry>, String> {
    if map.len() > MAX_MOD_LAYERS {
        return Err(format!(
            "multi-mod manifest [{section_name}] exceeds {MAX_MOD_LAYERS} layers"
        ));
    }
    let mut out = Vec::with_capacity(map.len());
    for (index, partial) in map {
        let Some(relative_path) = partial.path else {
            return Err(format!(
                "multi-mod manifest [{section_name}] entry {index} is missing Path"
            ));
        };
        validate_relative_path(&relative_path)?;
        let label = partial.label.unwrap_or_default();
        let storage_key = partial.storage.unwrap_or_default();
        out.push(WasmLayerEntry {
            relative_path,
            label,
            storage_key,
            rules_layer: partial.rules_layer,
        });
    }
    Ok(out)
}

impl WasmOrderManifest {
    pub fn encode(&self) -> String {
        let mut out = String::new();
        if !self.rules.is_empty() {
            push_layer_section(&mut out, "Rules", &self.rules);
        }
        if !self.ui.is_empty() {
            push_layer_section(&mut out, "UI", &self.ui);
        }
        out
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut rules = BTreeMap::<usize, PartialLayer>::new();
        let mut ui = BTreeMap::<usize, PartialLayer>::new();
        let mut section = "";

        for raw_line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = rest.trim();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let target = if section.eq_ignore_ascii_case("Rules") {
                &mut rules
            } else if section.eq_ignore_ascii_case("UI") {
                &mut ui
            } else {
                continue;
            };
            let Some((index_str, field)) = key.trim().split_once('.') else {
                continue;
            };
            let Ok(index) = index_str.parse::<usize>() else {
                return Err(format!("invalid layer index in {key:?}"));
            };
            if target.len() >= MAX_MOD_LAYERS && !target.contains_key(&index) {
                return Err(format!(
                    "multi-mod manifest [{section}] exceeds {MAX_MOD_LAYERS} layers"
                ));
            }
            let decoded = decode_value(value)?;
            let entry = target.entry(index).or_default();
            if field.eq_ignore_ascii_case("Path") {
                entry.path = Some(decoded);
            } else if field.eq_ignore_ascii_case("Label") {
                entry.label = Some(decoded);
            } else if field.eq_ignore_ascii_case("Storage") {
                entry.storage = Some(decoded);
            } else if field.eq_ignore_ascii_case("RulesLayer") {
                let layer = decoded.parse::<u8>().map_err(|_| {
                    format!("invalid RulesLayer {decoded:?} in multi-mod manifest")
                })?;
                if usize::from(layer) >= MAX_MOD_LAYERS {
                    return Err(format!(
                        "RulesLayer {layer} exceeds max layer {}",
                        MAX_MOD_LAYERS - 1
                    ));
                }
                entry.rules_layer = Some(layer);
            }
        }

        Ok(Self {
            rules: finalize_layers("Rules", rules)?,
            ui: finalize_layers("UI", ui)?,
        })
    }

    pub fn read_from_mod_dir(dir: &Path) -> Result<Option<Self>, String> {
        let path = dir.join(WASM_MANIFEST);
        let bytes = match crate::util::file_system::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| format!("{}: invalid UTF-8: {error}", path.display()))?;
        Self::parse(text).map(Some)
    }
}

/// Read a staged file referenced by a `vera-multimod/` manifest under `mod_dir`
/// with a strict byte bound and transparent `content_crypt` decoding.
///
/// Unlike `AssetManager::read_mod_file_bounded`, which only indexes top-level
/// loose files directly inside `mod_dir`, this supports validated nested paths
/// such as `vera-multimod/00-rules.wasm`.
pub fn read_staged_file_bounded(
    mod_dir: &Path,
    relative_path: &str,
    max_bytes: usize,
) -> Result<Option<std::sync::Arc<[u8]>>, String> {
    validate_relative_path(relative_path)?;
    let path = mod_dir.join(relative_path);
    let check_len = |len: u64| -> Result<(), String> {
        if len > max_bytes as u64 {
            return Err(format!(
                "file is too large ({len} bytes, limit is {max_bytes} bytes)"
            ));
        }
        Ok(())
    };

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        match crate::util::content_crypt::EncryptedFile::open_path(&path) {
            Ok(Some(sealed)) => {
                check_len(sealed.len())?;
                let bytes = sealed.read_all().map_err(|error| error.to_string())?;
                return Ok(Some(bytes.into()));
            }
            Ok(None) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        }
        let bytes = match crate::util::file_system::read_shared_admitted(&path, |len| {
            if len > max_bytes as u64 {
                Err(std::io::Error::new(
                    std::io::ErrorKind::FileTooLarge,
                    format!("file is too large ({len} bytes, limit is {max_bytes} bytes)"),
                ))
            } else {
                Ok(())
            }
        }) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if !crate::util::content_crypt::is_encrypted(&bytes) {
            return Ok(Some(bytes));
        }
        let decoded = crate::util::content_crypt::decode(bytes.to_vec(), Some(max_bytes as u64))
            .map_err(|error| error.to_string())?;
        Ok(Some(decoded.into()))
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::io::Read;
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let length = file.metadata().map_err(|error| error.to_string())?.len();
        if length > max_bytes as u64 {
            #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
            let sealed = crate::util::content_crypt::EncryptedFile::open_file(&file)
                .map_err(|error| error.to_string())?;
            #[cfg(any(target_os = "wasi", target_os = "horizon"))]
            let sealed = crate::util::content_crypt::EncryptedFile::open_path(&path)
                .map_err(|error| error.to_string())?;
            if let Some(sealed) = sealed {
                check_len(sealed.len())?;
                let bytes = sealed.read_all().map_err(|error| error.to_string())?;
                return Ok(Some(bytes.into()));
            }
        }
        check_len(length)?;
        let mut bytes = Vec::new();
        file.take((max_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        check_len(bytes.len() as u64)?;
        let decoded = crate::util::content_crypt::decode(bytes, Some(max_bytes as u64))
            .map_err(|error| error.to_string())?;
        Ok(Some(decoded.into()))
    }
}

impl MapAdditionsManifest {
    pub fn encode(&self) -> String {
        let mut out = String::from("[Additions]\n");
        for (idx, file) in self.files.iter().enumerate() {
            use std::fmt::Write as _;
            let _ = writeln!(out, "{idx}={}", encode_value(file));
        }
        out
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut files = BTreeMap::<usize, String>::new();
        let mut in_additions = false;
        for raw_line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                in_additions = rest.trim().eq_ignore_ascii_case("Additions");
                continue;
            }
            if !in_additions {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let Ok(index) = key.trim().parse::<usize>() else {
                continue;
            };
            let decoded = decode_value(value)?;
            validate_relative_path(&decoded)?;
            files.entry(index).or_insert(decoded);
        }
        if files.len() > MAX_MOD_LAYERS * 16 {
            return Err("multi-mod map-additions manifest has too many files".to_owned());
        }
        Ok(Self {
            files: files.into_values().collect(),
        })
    }

    pub fn read_from_mod_dir(dir: &Path) -> Result<Option<Self>, String> {
        let path = dir.join(ADDITIONS_MANIFEST);
        let bytes = match crate::util::file_system::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| format!("{}: invalid UTF-8: {error}", path.display()))?;
        Self::parse(text).map(Some)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn wasm_manifest_round_trips_and_validates() {
        let manifest = WasmOrderManifest {
            rules: vec![
                WasmLayerEntry {
                    relative_path: "vera-multimod/00-rules.wasm".into(),
                    label: "Base; Mod".into(),
                    storage_key: "BaseMod".into(),
                    rules_layer: None,
                },
                WasmLayerEntry {
                    relative_path: "vera-multimod/01-rules.wasm".into(),
                    label: "Addon \"One\"".into(),
                    storage_key: "AddonOne".into(),
                    rules_layer: None,
                },
            ],
            ui: vec![
                WasmLayerEntry {
                    relative_path: "vera-multimod/00-ui.wasm".into(),
                    label: "HUD Pack".into(),
                    storage_key: "HudPack".into(),
                    rules_layer: Some(0),
                },
                WasmLayerEntry {
                    relative_path: "vera-multimod/01-ui.wasm".into(),
                    label: "Addon HUD".into(),
                    storage_key: "AddonOne".into(),
                    rules_layer: Some(1),
                },
                WasmLayerEntry {
                    relative_path: "vera-multimod/02-ui.wasm".into(),
                    label: "UI Only".into(),
                    storage_key: "UiOnly".into(),
                    rules_layer: None,
                },
            ],
        };
        let encoded = manifest.encode();
        let parsed = WasmOrderManifest::parse(&encoded).unwrap();
        assert_eq!(parsed, manifest);

        assert!(WasmOrderManifest::parse("[Rules]\n0.Path=../escape.wasm\n").is_err());
        assert!(WasmOrderManifest::parse("[Rules]\n0.Path=/abs/rules.wasm\n").is_err());
        assert!(WasmOrderManifest::parse("[Rules]\n0.Label=MissingPath\n").is_err());
        assert!(
            WasmOrderManifest::parse(&format!(
                "[UI]\n0.Path=ui.wasm\n0.RulesLayer={MAX_MOD_LAYERS}\n"
            ))
            .is_err()
        );

        let mut too_many = String::from("[Rules]\n");
        for i in 0..=MAX_MOD_LAYERS {
            too_many.push_str(&format!("{i}.Path=vera-multimod/{i:02}-rules.wasm\n"));
        }
        assert!(WasmOrderManifest::parse(&too_many).is_err());
    }

    #[test]
    fn map_additions_manifest_round_trips_and_rejects_traversal() {
        let manifest = MapAdditionsManifest {
            files: vec![
                "vera-multimod/additions/00-ai.ini".into(),
                "vera-multimod/additions/01-extra.ini".into(),
            ],
        };
        let parsed = MapAdditionsManifest::parse(&manifest.encode()).unwrap();
        assert_eq!(parsed, manifest);
        assert!(MapAdditionsManifest::parse("[Additions]\n0=../bad.ini\n").is_err());
        assert!(MapAdditionsManifest::parse("[Additions]\n0=/abs/bad.ini\n").is_err());
    }

    #[test]
    fn missing_manifests_return_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            WasmOrderManifest::read_from_mod_dir(dir.path()).unwrap(),
            None
        );
        assert_eq!(
            MapAdditionsManifest::read_from_mod_dir(dir.path()).unwrap(),
            None
        );
    }

    #[test]
    fn composite_folder_key_is_deterministic_and_order_sensitive() {
        let ab = composite_folder_key(&["Alpha".into(), "Beta".into()]);
        let ab_lower = composite_folder_key(&["alpha".into(), "beta".into()]);
        let ba = composite_folder_key(&["Beta".into(), "Alpha".into()]);
        assert_eq!(ab, ab_lower);
        assert_ne!(ab, ba);
        assert!(ab.starts_with(COMPOSITE_KEY_PREFIX));
        assert_eq!(ab.len(), COMPOSITE_KEY_PREFIX.len() + 16);
    }

    #[test]
    fn read_staged_file_bounded_reads_nested_and_enforces_bounds_and_safety() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("vera-multimod");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("00-rules.wasm"), b"wasm-bytes").unwrap();

        let got = read_staged_file_bounded(dir.path(), "vera-multimod/00-rules.wasm", 64)
            .unwrap()
            .unwrap();
        assert_eq!(&*got, b"wasm-bytes");
        assert_eq!(
            read_staged_file_bounded(dir.path(), "vera-multimod/missing.wasm", 64).unwrap(),
            None
        );
        assert!(read_staged_file_bounded(dir.path(), "vera-multimod/00-rules.wasm", 4).is_err());
        assert!(read_staged_file_bounded(dir.path(), "../escape.wasm", 64).is_err());
    }
}
