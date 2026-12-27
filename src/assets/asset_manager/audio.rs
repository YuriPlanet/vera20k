//! Selected audio index/bag pair policy and loading for [`AssetStore`].

use crate::assets::audio_bag::AudioIndex;
use crate::assets::error::AssetError;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use crate::assets::mix_hash::mix_hash;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use super::ResolvedAssetFile;
use super::{AssetResolutionRef, AssetStore, RoomIniSources};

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
pub(super) struct SelectedAudioFile {
    source_archive: String,
    pub(super) entry_id: i32,
    loose_name: Option<String>,
}

#[derive(Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub(super) struct SelectedAudioPair {
    pub(super) idx: Option<SelectedAudioFile>,
    pub(super) bag: Option<SelectedAudioFile>,
}

impl<Room: RoomIniSources> AssetStore<Room> {
    /// Freeze the independent CCFile winners at native AudioIndex construction.
    /// `Init_Game @ 0x0052BBC7 -> AudioInit @ 0x00406B10 -> AudioIndex @ 0x004011C0` precedes bulk
    /// mounts at 0x0052C59C. `CCFile::Open @ 0x00473D10` chooses loose before registered
    /// MIXes; missing pair members must not become available from later mounts.
    pub(super) fn select_audio_pair(&mut self) {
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
}
