//! The exact verified room inputs travel with a recording, so playback works
//! offline after the lobby closes and after the installation's INIs are restored.
use super::{
    BoundRoomInis, OfficialRuleset, RoomIniManifest, RoomIniPack, Sources, MAX_ROOM_INI_BYTES,
    ini_name,
};
use crate::assets::asset_manager::AssetManager;
use crate::util::base64::{base64_decode, base64_encode};
use anyhow::{Result, ensure};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedRoomRules {
    pub manifest: RoomIniManifest,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub official: Option<OfficialRuleset>,
    zlib_base64: String,
}

impl RecordedRoomRules {
    pub fn capture(
        pack: &RoomIniPack,
        mode: &str,
        official: Option<&OfficialRuleset>,
    ) -> Result<Self> {
        pack.manifest.verify(&pack.bytes)?;
        ensure!(
            mode.is_empty() || ini_name(&mode.to_ascii_lowercase()),
            "invalid recorded rules mode"
        );
        if let Some(pin) = official {
            ensure!(
                pin.manifest() == pack.manifest,
                "recorded rules disagree with the official pin"
            );
        }
        let mut writer = ZlibEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(&pack.bytes)?;
        Ok(Self {
            manifest: pack.manifest.clone(),
            mode: mode.to_owned(),
            official: official.cloned(),
            zlib_base64: base64_encode(&writer.finish()?),
        })
    }

    pub fn bind(&self, assets: &AssetManager) -> Result<BoundRoomInis> {
        ensure!(
            self.manifest.valid()
                && (self.mode.is_empty() || ini_name(&self.mode.to_ascii_lowercase()))
                && self.zlib_base64.len() <= (MAX_ROOM_INI_BYTES + 65536).div_ceil(3) * 4,
            "invalid recorded room rules"
        );
        let compressed = base64_decode(&self.zlib_base64).map_err(anyhow::Error::msg)?;
        let mut stream = ZlibDecoder::new(compressed.as_slice());
        let mut bytes = Vec::new();
        (&mut stream)
            .take(self.manifest.byte_length as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            stream.total_in() == compressed.len() as u64,
            "trailing compressed room rules"
        );
        self.manifest.verify(&bytes)?;
        if let Some(pin) = &self.official {
            ensure!(
                pin.manifest() == self.manifest,
                "recorded official ruleset changed"
            );
            pin.verify_download(&bytes, &self.mode)?;
            return BoundRoomInis::bind_for_room(assets, &self.manifest, &bytes, &self.mode, true);
        }
        let sources: Sources = serde_json::from_slice(&bytes)?;
        ensure!(
            sources.names[..3].iter().all(|n| ini_name(n)),
            "invalid recorded gameplay roots"
        );
        let roots = assets.installed_ini_roots().with_gameplay_files(
            &sources.names[0],
            &sources.names[1],
            &sources.names[2],
        );
        BoundRoomInis::bind_with_roots(assets, &self.manifest, &bytes, &self.mode, Some(roots))
    }
}
