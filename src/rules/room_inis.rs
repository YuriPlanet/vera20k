//! Frozen gameplay INI sources for a VERA multiplayer room. Roles are selected by the
//! game. Only the host's resolved INI dependencies travel, and guests expand includes
//! against those supplied bytes. Retail data is addressed by digest in local archives.
mod official;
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
struct Sources {
    version: u8,
    names: [String; 5],
    roots: [Option<Content>; 5],
    #[serde(deserialize_with = "bounded_includes")]
    includes: BTreeMap<String, Content>,
    mod_rules: bool,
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
enum Content {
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
            if retail_sources::expands_directives(assets.ships_ares()) {
                let parsed = IniFile::from_bytes(bytes)?;
                let mut failed = None;
                let mut read = 0usize;
                process_directives(
                    parsed,
                    name,
                    |reference| {
                        let key = include_identity(reference);
                        if !dependency_name(&key) {
                            failed = Some("unsupported gameplay include name");
                            return Ok(None);
                        }
                        let found = match assets
                            .local_ref_bounded(&key, MAX_INPUT_BYTES.saturating_sub(read))
                        {
                            Ok(Some(found)) => found,
                            Ok(None) => return Ok(None),
                            Err(_) => {
                                failed = Some("included room INI exceeds limit");
                                return Ok(None);
                            }
                        };
                        read += found.bytes.len();
                        if !includes.contains_key(&key) {
                            if includes.len() >= MAX_INCLUDES {
                                failed = Some("too many room INI includes");
                                return Ok(None);
                            }
                            match add(&key, found.bytes) {
                                Ok(content) => {
                                    includes.insert(key, content);
                                }
                                Err(_) => {
                                    failed = Some("room INIs too large");
                                    return Ok(None);
                                }
                            }
                        }
                        Ok(Some(found.bytes.to_vec()))
                    },
                    DirectiveOptions::production(),
                )?;
                if let Some(message) = failed {
                    anyhow::bail!(message);
                }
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
            wire.version == 1 && wire.names == expected && wire.includes.len() <= MAX_INCLUDES,
            "room rules require different gameplay INI roots"
        );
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
            if retail_sources::expands_directives(assets.ships_ares()) {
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
            }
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

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::{
        MediaArchiveMode,
        test_support::{TestDirectory, audio_test_install},
    };

    #[test]
    fn stock_room_uses_the_guests_retail_archives_under_loose_overrides() {
        let baseline = b"[General]\nBuildSpeed=.70\n";
        let art = b"[UNIT]\nFrames=1\n";
        let ai = b"[AI]\nValue=1\n";
        let open = |label: &str, edited: bool| {
            let dir = audio_test_install(label);
            let archive = crate::map::source::test_support::make_new_format_mix_bytes(&[
                ("rulesmd.ini", &baseline[..]),
                ("artmd.ini", &art[..]),
                ("aimd.ini", &ai[..]),
            ]);
            std::fs::write(dir.path().join("expandmd01.mix"), archive).unwrap();
            if edited {
                std::fs::write(dir.path().join("rulesmd.ini"), "[General]\nBuildSpeed=9\n")
                    .unwrap();
            }
            let assets =
                AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
            (dir, assets)
        };
        let (_h, host) = open("host-stock-inis", false);
        let (_g, guest) = open("guest-edited-inis", true);
        let pack = RoomIniPack::capture(&host, "", true).unwrap();
        let wire: Sources = serde_json::from_slice(&pack.bytes).unwrap();
        assert!(matches!(wire.roots[0], Some(Content::Retail(_))));
        let bound = BoundRoomInis::bind(&guest, &pack.manifest, &pack.bytes, "").unwrap();
        assert_eq!(bound.raw("RULESMD.INI"), Some(Some(&baseline[..])));
    }

    #[test]
    fn text_dependencies_must_match_locally_and_never_travel_with_room_inis() {
        let open = |label: &str, value: &str| {
            let dir = TestDirectory::new(label);
            for (file, text) in [
                (
                    "rulesmd.ini",
                    "[#include]\n1=extra.txt\n[General]\nValue=base\n",
                ),
                ("artmd.ini", "[Art]\nA=1\n"),
                ("aimd.ini", "[AI]\nA=1\n"),
                ("extra.txt", value),
            ] {
                std::fs::write(dir.path().join(file), text).unwrap();
            }
            let assets = AssetManager::from_loose_root_with_ares_for_test(dir.path());
            (dir, assets)
        };
        let original = "[General]\nValue=local_dependency_34\n";
        let (_h, host) = open("host-text-include", original);
        let (_g, guest) = open("guest-text-include", original);
        let (_d, different) = open("different-text-include", "[General]\nValue=other\n");
        let pack = RoomIniPack::capture(&host, "", true).unwrap();
        assert!(
            !String::from_utf8_lossy(&pack.bytes).contains(&base64_encode(original.as_bytes()))
        );
        let bound = BoundRoomInis::bind(&guest, &pack.manifest, &pack.bytes, "").unwrap();
        let ini = &bound.get("rulesmd.ini").unwrap().as_ref().unwrap().ini;
        assert_eq!(
            ini.section("General").unwrap().get_for_test("Value"),
            Some("local_dependency_34")
        );
        assert!(BoundRoomInis::bind(&different, &pack.manifest, &pack.bytes, "").is_err());
    }

    #[test]
    fn include_expansion_uses_the_hosts_present_and_missing_files() {
        let open = |label: &str, extra: bool| {
            let dir = TestDirectory::new(label);
            for (file, text) in [
                (
                    "rulesmd.ini",
                    "[#include]\n1=host.ini\n2=optional.ini\n[General]\nValue=root\n",
                ),
                ("host.ini", "[General]\nValue=host\n"),
                ("aimd.ini", "[AI]\nX=1\n"),
                ("artmd.ini", "[Art]\nY=1\n"),
            ] {
                std::fs::write(dir.path().join(file), text).unwrap();
            }
            if extra {
                std::fs::write(dir.path().join("optional.ini"), "[General]\nValue=guest\n")
                    .unwrap();
            }
            let assets = AssetManager::from_loose_root_with_ares_for_test(dir.path());
            (dir, assets)
        };
        let (_h, host) = open("host-includes", false);
        let (_g, guest) = open("guest-includes", true);
        let pack = RoomIniPack::capture(&host, "", true).unwrap();
        let bound = BoundRoomInis::bind(&guest, &pack.manifest, &pack.bytes, "").unwrap();
        assert_eq!(
            bound
                .get("rulesmd.ini")
                .unwrap()
                .as_ref()
                .unwrap()
                .ini
                .section("General")
                .unwrap()
                .get_for_test("Value"),
            Some("host")
        );
        assert_eq!(bound.raw("optional.ini"), Some(None));
        let mut wire: Sources = serde_json::from_slice(&pack.bytes).unwrap();
        wire.includes
            .insert("unused.ini".into(), Content::File(String::new()));
        let bytes = serde_json::to_vec(&wire).unwrap();
        let manifest = RoomIniManifest {
            byte_length: bytes.len(),
            source_sha256: sha256_hex(&bytes),
        };
        assert!(BoundRoomInis::bind(&guest, &manifest, &bytes, "").is_err());
    }

    #[test]
    fn official_ruleset_accepts_ra2_roots_rejects_mixed_or_custom_roots_and_checks_edition() {
        use crate::rules::room_inis::official::OfficialFile;
        use crate::util::ini_roots::IniRoots;

        let file = |name: &str| {
            Some(OfficialFile {
                name: name.to_owned(),
                byte_length: 12,
                source_sha256: "11".repeat(32),
            })
        };
        let pin = |files: [Option<OfficialFile>; 5]| OfficialRuleset {
            version: "ra2-1.006-v1".into(),
            source_sha256: "22".repeat(32),
            byte_length: 128,
            files,
        };

        let ra2 = pin([
            file("rules.ini"),
            file("art.ini"),
            file("ai.ini"),
            file("mpbattle.ini"),
            None,
        ]);
        ra2.validate("MPBattle.ini").unwrap();
        assert!(ra2.matches_gameplay_roots(&IniRoots::ra2()));
        assert!(!ra2.matches_gameplay_roots(&IniRoots::default()));

        let yr = pin([
            file("rulesmd.ini"),
            file("artmd.ini"),
            file("aimd.ini"),
            file("mpbattlemd.ini"),
            None,
        ]);
        yr.validate("MPBattleMD.ini").unwrap();
        assert!(yr.matches_gameplay_roots(&IniRoots::default()));
        assert!(!yr.matches_gameplay_roots(&IniRoots::ra2()));

        let mixed = pin([
            file("rules.ini"),
            file("artmd.ini"),
            file("ai.ini"),
            file("mpbattle.ini"),
            None,
        ]);
        assert!(mixed.validate("MPBattle.ini").is_err());

        let custom = pin([
            file("my-rules.ini"),
            file("art.ini"),
            file("ai.ini"),
            file("mpbattle.ini"),
            None,
        ]);
        assert!(custom.validate("MPBattle.ini").is_err());
        assert!(!custom.matches_gameplay_roots(&IniRoots::ra2()));
    }

    #[test]
    fn retail_ra2_modes_and_local_pack_build_from_ra2_local_mix() {
        use crate::rules::room_inis::official::OfficialFile;
        use crate::util::ini_roots::{IniProfile, IniRootConfig};
        let Some((retail_dir, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let assets = AssetManager::with_mod(&retail_dir, None, MediaArchiveMode::STOCK_DIGITAL)
            .unwrap()
            .with_ini_roots(&IniRootConfig {
                profile: IniProfile::Ra2,
                ..Default::default()
            })
            .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        assert_eq!(modes.len(), 8);
        let shipped = ShippedInis::new(&assets);
        for mode in &modes {
            let expected =
                crate::skirmish_launch::SkirmishLaunchMode::stock_ra2(mode.id).expect("RA2 mode");
            assert_eq!(
                crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(mode),
                expected
            );
            let names = [
                "rules.ini",
                "art.ini",
                "ai.ini",
                &mode.override_file.to_ascii_lowercase(),
                "langrule.ini",
            ];
            let mut files: [Option<OfficialFile>; 5] = [None, None, None, None, None];
            let mut roots = [None, None, None, None, None];
            for (i, name) in names.iter().enumerate() {
                if *name == "langrule.ini" {
                    continue;
                }
                let (archive, bytes) = shipped.shipped(name).expect("shipped RA2 INI");
                assert_eq!(archive, "ra2.mix");
                files[i] = Some(OfficialFile {
                    name: (*name).to_owned(),
                    byte_length: bytes.len(),
                    source_sha256: sha256_hex(bytes),
                });
                roots[i] = Some(Content::File(base64_encode(bytes)));
            }
            let bytes = serde_json::to_vec(&Sources {
                version: 1,
                names: names.map(str::to_owned),
                roots,
                includes: Default::default(),
                mod_rules: false,
            })
            .unwrap();
            let pin = OfficialRuleset {
                version: "ra2-1.006-v1".into(),
                source_sha256: sha256_hex(&bytes),
                byte_length: bytes.len(),
                files,
            };
            let pack = pin
                .local_pack(&assets, &mode.override_file)
                .unwrap()
                .expect("retail RA2 local_pack");
            assert_eq!(pack.manifest, pin.manifest());
            let bound = BoundRoomInis::bind_for_room(
                &assets,
                &pack.manifest,
                &pack.bytes,
                &mode.override_file,
                true,
            )
            .unwrap();
            assert!(bound.get("rules.ini").is_some_and(Option::is_some));
        }
    }
}
