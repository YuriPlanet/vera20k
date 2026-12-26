//! Frozen gameplay INI sources for a VERA multiplayer room. Roles are selected by the
//! game. Only the host's resolved INI dependencies travel, and guests expand includes
//! against those supplied bytes. Retail data is addressed by digest in local archives.
pub mod official;
mod recorded;
pub use recorded::RecordedRoomRules;
pub use official::OfficialRuleset;
use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::{
    IniFile,
    directives::{DirectiveOptions, include_identity, process_directives},
};
use crate::rules::retail_sources::{self, AiFile, IniSourceIdentity, SelectedIni, ShippedInis};
use crate::util::base64::{base64_decode, base64_encode};
use crate::util::sha256::sha256_hex;
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const MAX_ROOM_INI_BYTES: usize = 8 * 1024 * 1024;
const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_INCLUDES: usize = 1024;

/// The room's advertised gameplay INI roots (for example `rules.ini` in RA2
/// mode vs `rulesmd.ini` in Yuri's Revenge) do not match this installation's
/// active gameplay INI roots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameplayIniRootsMismatch;

impl std::fmt::Display for GameplayIniRootsMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("room rules require different gameplay INI roots")
    }
}

impl std::error::Error for GameplayIniRootsMismatch {}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomIniManifest {
    pub source_sha256: String,
    pub byte_length: usize,
}

impl RoomIniManifest {
    pub fn valid(&self) -> bool {
        (1..=MAX_ROOM_INI_BYTES).contains(&self.byte_length)
            && crate::util::transfer_digest::valid_source_sha256(&self.source_sha256)
    }

    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            self.valid()
                && bytes.len() == self.byte_length
                && sha256_hex(bytes) == self.source_sha256,
            "room INI pack differs from the advertised file"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoomIniPack {
    pub manifest: RoomIniManifest,
    pub bytes: Arc<[u8]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub version: u8,
    pub names: [String; 5],
    pub roots: [Option<Content>; 5],
    #[serde(deserialize_with = "bounded_includes")]
    pub includes: BTreeMap<String, Content>,
    pub mod_rules: bool,
}

fn bounded_includes<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<BTreeMap<String, Content>, D::Error> {
    struct Includes;
    impl<'de> serde::de::Visitor<'de> for Includes {
        type Value = BTreeMap<String, Content>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("bounded gameplay INI includes")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut input: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some(key) = input.next_key::<String>()? {
                if out.len() >= MAX_INCLUDES || !dependency_name(&key) || out.contains_key(&key) {
                    return Err(serde::de::Error::custom(
                        "invalid or duplicate room INI include",
                    ));
                }
                out.insert(key, input.next_value()?);
            }
            Ok(out)
        }
    }
    decoder.deserialize_map(Includes)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Content {
    Retail(String),
    Edit {
        base: String,
        prefix: usize,
        suffix: usize,
        data: String,
    },
    File(String),
    // A non-INI include stays in the player's installation. Only its hash travels.
    Installed(String),
}

impl Content {
    fn capture(bytes: &[u8], stock: Option<&[u8]>) -> Self {
        if let Some(base) = stock {
            if base == bytes {
                return Self::Retail(sha256_hex(base));
            }
            let prefix = base.iter().zip(bytes).take_while(|(a, b)| a == b).count();
            let suffix = base[prefix..]
                .iter()
                .rev()
                .zip(bytes[prefix..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            if prefix + suffix > 128 {
                return Self::Edit {
                    base: sha256_hex(base),
                    prefix,
                    suffix,
                    data: base64_encode(&bytes[prefix..bytes.len() - suffix]),
                };
            }
        }
        Self::File(base64_encode(bytes))
    }

    fn read_include(
        &self,
        name: &str,
        assets: &AssetManager,
        stock: &ShippedInis<'_>,
        remaining: &mut usize,
    ) -> Result<Vec<u8>> {
        if ini_name(name) {
            return self.read(name, stock, remaining);
        }
        let Self::Installed(digest) = self else {
            anyhow::bail!("only gameplay INIs can be included in the snapshot");
        };
        let file = assets
            .local_ref_bounded(name, *remaining)?
            .ok_or_else(|| anyhow!("the room needs {name}"))?;
        ensure!(
            sha256_hex(file.bytes) == *digest,
            "the room requires a different {name}"
        );
        *remaining -= file.bytes.len();
        Ok(file.bytes.to_vec())
    }

    fn read(&self, name: &str, stock: &ShippedInis<'_>, remaining: &mut usize) -> Result<Vec<u8>> {
        let retail = |digest: &str| -> Result<&[u8]> {
            let bytes = stock
                .shipped(name)
                .map(|(_, b)| b)
                .ok_or_else(|| anyhow!("the room needs the original {name}"))?;
            ensure!(
                bytes.len() <= MAX_INPUT_BYTES && sha256_hex(bytes) == digest,
                "the room requires a different original {name}"
            );
            Ok(bytes)
        };
        let bytes = match self {
            Self::Retail(digest) => {
                let b = retail(digest)?;
                ensure!(b.len() <= *remaining, "room INIs too large");
                b.to_vec()
            }
            Self::Installed(_) => anyhow::bail!("room INI {name} has no shared source"),
            Self::File(text) => base64_decode(text).map_err(anyhow::Error::msg)?,
            Self::Edit {
                base,
                prefix,
                suffix,
                data,
            } => {
                let b = retail(base)?;
                let saved = prefix
                    .checked_add(*suffix)
                    .filter(|n| *n <= b.len())
                    .ok_or_else(|| anyhow!("invalid room INI edit"))?;
                let middle = base64_decode(data).map_err(anyhow::Error::msg)?;
                ensure!(saved + middle.len() <= *remaining, "room INIs too large");
                [&b[..*prefix], middle.as_slice(), &b[b.len() - suffix..]].concat()
            }
        };
        *remaining = remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| anyhow!("room INIs too large"))?;
        Ok(bytes)
    }
}

fn names(assets: &AssetManager, mode: &str) -> [String; 5] {
    let roots = assets.installed_ini_roots();
    [roots.rules(), roots.art(), roots.ai(), mode, "langrule.ini"].map(|v| v.to_ascii_lowercase())
}

fn ini_name(name: &str) -> bool {
    name.ends_with(".ini") && dependency_name(name)
}

fn dependency_name(name: &str) -> bool {
    name.len() <= 240
        && name.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with([' ', '.'])
                && !part
                    .chars()
                    .any(|c| c.is_control() || r#"\\:*?"<>|"#.contains(c))
        })
        && !matches!(
            name.rsplit('/').next().unwrap_or(""),
            "ra2.ini" | "ra2md.ini" | "vera.ini" | "settings.ini" | "spawn.ini" | "ddraw.ini"
        )
}

impl RoomIniPack {
    pub fn capture(assets: &AssetManager, mode: &str, computers: bool) -> Result<Self> {
        let _reader = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
        let stock = ShippedInis::new(assets);
        let names = names(assets, mode);
        let mut roots = [None, None, None, None, None];
        let mut includes = BTreeMap::new();
        let mut remaining = MAX_INPUT_BYTES;
        let mut add = |name: &str, bytes: &[u8]| -> Result<Content> {
            // An encrypted mod's INIs stay on this machine: every player gets
            // the mod, and its keys, from the launcher.
            ensure!(
                !assets.from_encrypted_file(name),
                "{name} belongs to an encrypted mod, whose rules do not travel"
            );
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or_else(|| anyhow!("room INIs too large"))?;
            Ok(if ini_name(name) {
                Content::capture(bytes, stock.shipped(name).map(|(_, b)| b))
            } else {
                Content::Installed(sha256_hex(bytes))
            })
        };
        for (i, name) in names.iter().enumerate() {
            if (i == 3 && name.is_empty()) || (i == 4 && !assets.mod_selected()) {
                continue;
            }
            ensure!(ini_name(name), "unsupported gameplay INI name");
            let original_ai = i == 2
                && retail_sources::match_ai_file(assets, true, computers) == AiFile::Original;
            let source = if original_ai {
                stock.shipped(name).map(|(_, b)| b)
            } else {
                None
            };
            let bytes = match source {
                Some(original) => Some(original),
                None => assets
                    .local_ref_bounded(name, MAX_INPUT_BYTES)?
                    .map(|r| r.bytes),
            };
            let Some(bytes) = bytes else {
                ensure!(i >= 3, "missing gameplay INI {name}");
                continue;
            };
            roots[i] = Some(add(name, bytes)?);
            // Every build expands the room INIs' own directives: Ares'
            // `[#include]` when the game reads the Ares way, Phobos' `$Include`
            // and `$Inherits` from their data.
            let parsed = IniFile::from_bytes(bytes)?;
            let mut failed: Option<anyhow::Error> = None;
            let mut read = 0usize;
            process_directives(
                parsed,
                name,
                |reference| {
                    if failed.is_some() {
                        return Ok(None);
                    }
                    let key = include_identity(reference);
                    if !dependency_name(&key) {
                        failed = Some(anyhow!("unsupported gameplay include name"));
                        return Ok(None);
                    }
                    let found = match assets
                        .local_ref_bounded(&key, MAX_INPUT_BYTES.saturating_sub(read))
                    {
                        Ok(Some(found)) => found,
                        Ok(None) => return Ok(None),
                        Err(_) => {
                            failed = Some(anyhow!("included room INI exceeds limit"));
                            return Ok(None);
                        }
                    };
                    read += found.bytes.len();
                    if !includes.contains_key(&key) {
                        if includes.len() >= MAX_INCLUDES {
                            failed = Some(anyhow!("too many room INI includes"));
                            return Ok(None);
                        }
                        match add(&key, found.bytes) {
                            Ok(content) => {
                                includes.insert(key, content);
                            }
                            Err(error) => {
                                failed = Some(error);
                                return Ok(None);
                            }
                        }
                    }
                    Ok(Some(found.bytes.to_vec()))
                },
                DirectiveOptions::production(),
            )?;
            if let Some(error) = failed {
                return Err(error);
            }
        }
        let bytes = serde_json::to_vec(&Sources {
            version: 1,
            names,
            roots,
            includes,
            mod_rules: assets.mod_supplies(assets.ini_roots().rules()),
        })?;
        ensure!(
            bytes.len() <= MAX_ROOM_INI_BYTES,
            "room INI pack exceeds 8 MiB"
        );
        Ok(Self {
            manifest: RoomIniManifest {
                source_sha256: sha256_hex(&bytes),
                byte_length: bytes.len(),
            },
            bytes: bytes.into(),
        })
    }
}

/// Parsed, room-local originals for the same selectors used by the loader and agreement.
pub struct BoundRoomInis {
    pub gameplay_roots: Option<crate::util::ini_roots::IniRoots>,
    files: BTreeMap<String, Option<SelectedIni>>,
    pub mod_rules: bool,
    raw: BTreeMap<String, Option<Arc<[u8]>>>,
    pub shared_files: BTreeSet<String>,
}

impl crate::assets::asset_manager::RoomIniSources for BoundRoomInis {
    fn gameplay_roots(&self) -> Option<&crate::util::ini_roots::IniRoots> {
        self.gameplay_roots.as_ref()
    }

    fn raw(&self, name: &str) -> Option<Option<&[u8]>> {
        if !name
            .as_bytes()
            .last_chunk::<4>()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(b".ini"))
        {
            return None;
        }
        self.raw
            .get(&include_identity(name))
            .map(|source| source.as_deref())
    }
}

impl BoundRoomInis {
    pub fn raw(&self, name: &str) -> Option<Option<&[u8]>> {
        crate::assets::asset_manager::RoomIniSources::raw(self, name)
    }

    pub fn get(&self, name: &str) -> Option<&Option<SelectedIni>> {
        self.files.get(&name.to_ascii_lowercase())
    }

    pub fn bind(
        assets: &AssetManager,
        manifest: &RoomIniManifest,
        bytes: &[u8],
        mode: &str,
    ) -> Result<Self> {
        Self::bind_for_room(assets, manifest, bytes, mode, false)
    }

    pub fn bind_for_room(
        assets: &AssetManager,
        manifest: &RoomIniManifest,
        bytes: &[u8],
        mode: &str,
        official: bool,
    ) -> Result<Self> {
        let gameplay_roots =
            official.then(|| assets.installed_ini_roots().with_official_gameplay_files());
        Self::bind_with_roots(assets, manifest, bytes, mode, gameplay_roots)
    }

    fn bind_with_roots(
        assets: &AssetManager,
        manifest: &RoomIniManifest,
        bytes: &[u8],
        mode: &str,
        gameplay_roots: Option<crate::util::ini_roots::IniRoots>,
    ) -> Result<Self> {
        let roots = gameplay_roots
            .as_ref()
            .unwrap_or_else(|| assets.installed_ini_roots());
        let expected = [roots.rules(), roots.art(), roots.ai(), mode, "langrule.ini"]
            .map(str::to_ascii_lowercase);
        manifest.verify(bytes)?;
        let wire: Sources = serde_json::from_slice(bytes)?;
        ensure!(
            wire.version == 1 && wire.includes.len() <= MAX_INCLUDES,
            "invalid room rules pack"
        );
        if wire.names != expected {
            return Err(GameplayIniRootsMismatch.into());
        }
        let stock = ShippedInis::new(assets);
        let mut remaining = MAX_INPUT_BYTES;
        let mut includes = BTreeMap::<String, Vec<u8>>::new();
        let _reader = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
        let mut files = BTreeMap::new();
        let mut raw_sources = BTreeMap::new();
        for (i, (name, file)) in wire.names.iter().zip(&wire.roots).enumerate() {
            ensure!(
                (i == 3 && name.is_empty()) || ini_name(name),
                "invalid room INI root"
            );
            let Some(file) = file else {
                ensure!(i >= 3, "missing required room INI");
                raw_sources.insert(name.clone(), None);
                files.insert(name.clone(), None);
                continue;
            };
            let raw = file.read(name, &stock, &mut remaining)?;
            let physical_ini = IniFile::from_bytes(&raw)?;
            let mut selected = SelectedIni {
                ini: physical_ini.clone(),
                physical_ini,
                included_sources: Vec::new(),
                directive_diagnostics: Vec::new(),
                source: IniSourceIdentity {
                    logical_name: name.clone(),
                    source_archive: "room".into(),
                    entry_id: crate::assets::mix_hash::mix_hash(name),
                    payload_len: raw.len(),
                    source_sha256: sha256_hex(&raw),
                },
            };
            // The same expansion every build applies to the same INI.
            let mut read_bytes = 0usize;
            let mut input_error = None;
            let expanded = process_directives(
                selected.ini,
                name,
                |reference| {
                    let key = include_identity(reference);
                    let Some(content) = wire.includes.get(&key) else {
                        if ini_name(&key) {
                            raw_sources.entry(key).or_insert(None);
                        }
                        return Ok(None);
                    };
                    let data = match includes.entry(key.clone()) {
                        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            // Resolve an external dependency only when the game reader asks for it.
                            match content.read_include(&key, assets, &stock, &mut remaining) {
                                Ok(bytes) => entry.insert(bytes),
                                Err(error) => {
                                    input_error = Some(error);
                                    return Ok(None);
                                }
                            }
                        }
                    };
                    read_bytes = read_bytes.saturating_add(data.len());
                    if read_bytes > MAX_INPUT_BYTES {
                        return Err("room INI includes exceed limit".into());
                    }
                    Ok(Some(data.clone()))
                },
                DirectiveOptions::production(),
            )?;
            if let Some(error) = input_error {
                return Err(error);
            }
            ensure!(
                read_bytes <= MAX_INPUT_BYTES,
                "room INI includes exceed limit"
            );
            selected.ini = expanded.ini;
            selected.directive_diagnostics = expanded.diagnostics;
            raw_sources.insert(name.clone(), Some(raw.into()));
            files.insert(name.clone(), Some(selected));
        }
        ensure!(
            includes.len() == wire.includes.len(),
            "the pack contains unused INIs or needs a different INI reader"
        );
        for (name, data) in includes {
            if ini_name(&name) {
                raw_sources.entry(name).or_insert_with(|| Some(data.into()));
            }
        }
        let shared_files = raw_sources
            .keys()
            .filter(|n| !n.is_empty())
            .map(|n| n.to_ascii_uppercase())
            .collect();
        Ok(Self {
            files,
            gameplay_roots,
            mod_rules: wire.mod_rules,
            raw: raw_sources,
            shared_files,
        })
    }
}
