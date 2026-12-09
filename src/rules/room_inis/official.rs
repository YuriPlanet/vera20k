//! A release pin is published by the lobby outside host-controlled settings.
//! A matching local installation and a Cloudflare download build identical inputs.
use super::{
    Content, MAX_INPUT_BYTES, MAX_ROOM_INI_BYTES, RoomIniManifest, RoomIniPack, Sources, ini_name,
};
use crate::assets::asset_manager::AssetManager;
use crate::rules::retail_sources::ShippedInis;
use crate::util::{
    base64::{base64_decode, base64_encode},
    sha256::sha256_hex,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfficialFile {
    pub name: String,
    pub byte_length: usize,
    pub source_sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfficialRuleset {
    pub version: String,
    pub source_sha256: String,
    pub byte_length: usize,
    pub files: [Option<OfficialFile>; 5],
}

impl OfficialRuleset {
    const YR_ROOTS: [&str; 3] = ["rulesmd.ini", "artmd.ini", "aimd.ini"];
    const RA2_ROOTS: [&str; 3] = ["rules.ini", "art.ini", "ai.ini"];

    pub fn manifest(&self) -> RoomIniManifest {
        RoomIniManifest {
            source_sha256: self.source_sha256.clone(),
            byte_length: self.byte_length,
        }
    }

    fn roots(&self) -> Result<[&'static str; 3]> {
        match self.files[0].as_ref().map(|file| file.name.as_str()) {
            Some("rulesmd.ini") => Ok(Self::YR_ROOTS),
            Some("rules.ini") => Ok(Self::RA2_ROOTS),
            _ => anyhow::bail!("invalid official gameplay INI"),
        }
    }

    /// Whether this release pins original Red Alert 2's non-md gameplay roots
    /// (`rules.ini`, `art.ini`, `ai.ini`).
    pub fn is_ra2(&self) -> bool {
        self.files[0]
            .as_ref()
            .is_some_and(|file| file.name.eq_ignore_ascii_case("rules.ini"))
    }

    fn names(&self, mode: &str) -> Result<[String; 5]> {
        let [rules, art, ai] = self.roots()?;
        Ok([rules, art, ai, mode, "langrule.ini"].map(str::to_ascii_lowercase))
    }

    pub fn matches_gameplay_roots(&self, roots: &crate::util::ini_roots::IniRoots) -> bool {
        self.roots().is_ok_and(|[rules, art, ai]| {
            roots.rules().eq_ignore_ascii_case(rules)
                && roots.art().eq_ignore_ascii_case(art)
                && roots.ai().eq_ignore_ascii_case(ai)
        })
    }

    pub fn validate(&self, mode: &str) -> Result<()> {
        ensure!(
            !self.version.is_empty()
                && self.version.len() <= 48
                && self.version.bytes().all(|c| c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == b'.'
                    || c == b'-')
                && self.manifest().valid(),
            "invalid official ruleset"
        );
        let names = self.names(mode)?;
        let mut size = 0usize;
        for (i, (file, name)) in self.files.iter().zip(names).enumerate() {
            if let Some(file) = file {
                ensure!(
                    ini_name(&name)
                        && file.name == name
                        && !(name.contains('/') || name.contains('\\'))
                        && (1..=MAX_ROOM_INI_BYTES).contains(&file.byte_length)
                        && crate::util::transfer_digest::valid_source_sha256(&file.source_sha256),
                    "invalid official gameplay INI"
                );
                size += file.byte_length;
            } else {
                ensure!(i >= 3, "missing official gameplay INI");
            }
        }
        ensure!(
            size <= MAX_INPUT_BYTES,
            "official gameplay INIs exceed limit"
        );
        Ok(())
    }

    pub fn local_pack(&self, assets: &AssetManager, mode: &str) -> Result<Option<RoomIniPack>> {
        self.validate(mode)?;
        let names = self.names(mode)?;
        let retail = ShippedInis::new(assets);
        let mut roots = [None, None, None, None, None];
        for (i, file) in self.files.iter().enumerate() {
            let Some(file) = file else {
                continue;
            };
            let matches = |bytes: &&[u8]| {
                bytes.len() == file.byte_length && sha256_hex(bytes) == file.source_sha256
            };
            let source = retail
                .shipped(&file.name)
                .map(|(_, b)| b)
                .filter(matches)
                .or_else(|| {
                    assets
                        .local_ref_bounded(&file.name, file.byte_length)
                        .ok()
                        .flatten()
                        .map(|f| f.bytes)
                        .filter(matches)
                });
            let Some(bytes) = source else {
                return Ok(None);
            };
            roots[i] = Some(Content::File(base64_encode(bytes)));
        }
        let bytes = serde_json::to_vec(&Sources {
            version: 1,
            names,
            roots,
            includes: Default::default(),
            mod_rules: false,
        })?;
        let manifest = self.manifest();
        manifest.verify(&bytes)?;
        Ok(Some(RoomIniPack {
            manifest,
            bytes: bytes.into(),
        }))
    }

    pub fn verify_download(&self, bytes: &[u8], mode: &str) -> Result<RoomIniPack> {
        self.validate(mode)?;
        let names = self.names(mode)?;
        let manifest = self.manifest();
        manifest.verify(bytes)?;
        let sources: Sources = serde_json::from_slice(bytes)?;
        ensure!(
            sources.version == 1
                && sources.names == names
                && !sources.mod_rules
                && sources.includes.is_empty(),
            "unexpected official rules sources"
        );
        for (declared, actual) in self.files.iter().zip(sources.roots) {
            match (declared, actual) {
                (Some(file), Some(Content::File(text))) => {
                    let bytes = base64_decode(&text).map_err(anyhow::Error::msg)?;
                    ensure!(
                        bytes.len() == file.byte_length && sha256_hex(&bytes) == file.source_sha256,
                        "official INI verification failed"
                    );
                }
                (None, None) => {}
                _ => anyhow::bail!("unexpected official INI"),
            }
        }
        Ok(RoomIniPack {
            manifest,
            bytes: bytes.into(),
        })
    }
}
