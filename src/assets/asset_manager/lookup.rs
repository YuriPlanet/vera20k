//! File lookup, bounded resolution, CRC cache, name pinning, and archive
//! inspection for [`AssetStore`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::assets::error::AssetError;
use crate::assets::mix_archive::{MixArchive, SharedBytes};
use crate::assets::mix_hash::mix_hash;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use super::UnkeptAssetFile;
use super::loose::{LooseAsset, check_asset_read_limit};
use super::{
    AssetLocation, AssetResolutionRef, AssetStore, MixFileLoad, NamedArchive, NamedArchiveLocation,
    PinnedNames, ResolvedAssetFile, RoomIniSources, UnmountedArchive, nested_archive,
};

impl<Room: RoomIniSources> AssetStore<Room> {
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

    pub(super) fn resolve_file(&self, name: &str) -> Option<ResolvedAssetFile<'_>> {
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
            keeps_md_order: false,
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
    pub(super) fn pinned(&self, name: &str) -> Option<(&PinnedNames, i32)> {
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

    pub(super) fn lookup_asset_entry(&self, name: &str) -> Option<(&NamedArchive, i32)> {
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
    pub(super) fn lookup_location_for_name(&self, name: &str) -> Option<AssetLocation> {
        self.lookup_index.get(&mix_hash(name)).copied()
    }

    pub(super) fn rebuild_indexes(&mut self) {
        self.lookup_index.clear();

        for (archive_index, named) in self.archives.iter().enumerate() {
            index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        }
    }
}

/// Index `archive`, mounted at `archive_index`, behind the archives `index`
/// already holds: an entry id an earlier archive holds keeps that archive, as
/// first-match resolution (`MixFileSystem__Resolve_First @ 0x005B4430`) finds.
pub(super) fn index_first_matches(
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

pub(super) fn archive_name_matches(stored_name: &str, requested_name: &str) -> bool {
    archive_lookup_keys(stored_name)
        .iter()
        .any(|key| key.eq_ignore_ascii_case(requested_name))
}

pub(super) fn archive_lookup_keys(name: &str) -> Vec<String> {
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
