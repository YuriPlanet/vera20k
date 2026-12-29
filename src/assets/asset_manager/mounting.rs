//! Archive mounting lifecycle (startup, theater, sidebar, loading, movie,
//! language, wildcard) and save-load lookup authority rollback for
//! [`AssetStore`].

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::assets::error::AssetError;
use crate::assets::mix_archive::MixArchive;
use crate::assets::mix_hash::mix_hash;
use crate::util::archive_names::ArchiveNames;

#[cfg(target_os = "horizon")]
use super::HORIZON_STARTUP_ARCHIVES;
use super::install_policy::{ArchiveIssue, StartupArchivePolicy, is_md_startup_archive};
use super::lookup::{archive_name_matches, index_first_matches};
use super::loose::retail_enumerated_file;
use super::{
    AssetStore, ClientArchives, MediaArchiveMode, NamedArchive, NamedArchiveLocation, PinnedNames,
    RoomIniSources, WildcardMount,
};

/// Reversible current-resolution authority for a fallible VERA save candidate.
/// Archive bytes remain shared through MixArchive's retained backing storage.
struct SavedLoadLookupAuthority {
    pinned_names: Option<PinnedNames>,
    archives: Vec<NamedArchive>,
    active_theater: Option<String>,
    active_theater_archives: Vec<String>,
    active_sidebar_archives: Vec<String>,
}

const SIDEBAR_RETIRED_PALETTES: [&str; 5] = [
    "YRII.PAL",
    "OBSERVER.PAL",
    "SIDEBAR.PAL",
    "SIDEBAR.PAL",
    "UIBKGD.PAL",
];

/// Named nested archives shipped by the active retail RA2/YR install.
///
/// Retail constructs archives by name. It does not scan arbitrary payloads
/// looking for plausible MIX headers; doing so misclassifies SHP and CSF data.
pub(super) const KNOWN_NESTED_MIX_NAMES: &[&str] = &[
    "audio.mix",
    "audiomd.mix",
    "cache.mix",
    "cachemd.mix",
    "cameo.mix",
    "cameomd.mix",
    "cameos.mix",
    "conquer.mix",
    "conqmd.mix",
    "des.mix",
    "desert.mix",
    "generic.mix",
    "genermd.mix",
    "isodes.mix",
    "isodesmd.mix",
    "isogen.mix",
    "isogenmd.mix",
    "isolun.mix",
    "isolunmd.mix",
    "isosnomd.mix",
    "isosnow.mix",
    "isotemp.mix",
    "isotem.mix",
    "isotemmd.mix",
    "isourb.mix",
    "isourbmd.mix",
    "isoubn.mix",
    "isoubnmd.mix",
    "load.mix",
    "loadmd.mix",
    "local.mix",
    "localmd.mix",
    "lun.mix",
    "lunar.mix",
    "neutral.mix",
    "ntrlmd.mix",
    "sidec01.mix",
    "sidec01md.mix",
    "sidec02.mix",
    "sidec02md.mix",
    "sidenc01.mix",
    "sidenc02.mix",
    "sno.mix",
    "snow.mix",
    "snowmd.mix",
    "tem.mix",
    "temperat.mix",
    "ubn.mix",
    "urb.mix",
    "urban.mix",
    "urbann.mix",
];

/// Active Yuri's Revenge requires both masters, in this order.
pub const MASTER_ARCHIVES: [&str; 2] = ["ra2md.mix", "ra2.mix"];

impl<Room: RoomIniSources> AssetStore<Room> {
    /// Register the loading-screen archive pair at the scenario-load boundary.
    ///
    /// Retail constructs the MD archive first and returns immediately when
    /// either archive is unavailable.
    ///
    /// Native mounts `LOADMD.MIX` then `LOAD.MIX`, so MD duplicates win the
    /// first-match scan. `-ra2` keeps that pair: the RA2 INI roots make the
    /// *data* come from ra2.mix, while the MD archives remain the fallback for
    /// shell artwork (pointers, buttons, PALs, rank insignia) that the retail
    /// YR install keeps only inside its MD masters. Dropping them left those
    /// resources unresolvable.
    pub fn register_loading_archives(&mut self) -> Result<bool, AssetError> {
        // Native order is MD first, but in `-ra2` the first-match scan would
        // then resolve campaign background/title/bar SHPs (LS800BkgdName from
        // MISSION.INI, TTLBR*/SPLDBR*) to the YR copies in `loadmd.mix`. Mount
        // the base archive first so original RA2 loading art wins the lookup,
        // then add `loadmd.mix` as a fallback for art only shipped in YR.
        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("load.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("loadmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("loadmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("load.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    /// Register the neutral shell archive pair at the shell-init boundary.
    ///
    /// `Shell_LoadNeutralMixArchives @ 0x00534E50` constructs `NTRLMD.MIX`
    /// first and returns immediately when it is unavailable, then constructs
    /// `NEUTRAL.MIX`. Their registration order makes MD duplicates win retail's
    /// first-match archive scan.
    pub fn register_neutral_archives(&mut self) -> Result<bool, AssetError> {
        // Native order is MD first, so MD duplicates would win the first-match
        // scan. Mount the base archive first in `-ra2` so original RA2 shell
        // art wins, then add the MD member purely as a fallback for artwork
        // only shipped inside the YR master. Both paths still require the
        // base `neutral.mix` (it holds the required SDBTNANM.SHP button art).
        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("neutral.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("ntrlmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("ntrlmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("neutral.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    /// Register an additional named archive at the tail of the search list.
    ///
    /// This matches `MixFileClass__Constructor_Registered @ 0x005B3C20`.
    /// Existing archives retain priority and an already registered name is a
    /// no-op.
    pub fn load_nested(&mut self, name: &str) -> Result<(), AssetError> {
        self.mount_named_archive(name, true).map(|_| ())
    }

    /// InitSideMixFiles534FA0 and Ares1002FA00 retain the actual Side
    /// separately from this signed MIX selector. See ares_side_sidebar corpus.
    /// On failure the native caller aborts loading; partial MD registration is
    /// retained until the next attempt. VERA's saved-load transaction may roll
    /// registrations back, but this method does not invent a native rollback.
    pub fn activate_sidebar_archives(&mut self, mix_index: i32) -> Result<bool, AssetError> {
        let adjusted = mix_index.wrapping_sub(1);
        if adjusted < 0 {
            // Current enrolled retail4A80D0 returns2;534FC6 accepts only0/1.
            // This failure precedes destruction of the old archive slots.
            return Ok(false);
        }
        let index = adjusted.wrapping_add(1);
        let old = std::mem::take(&mut self.active_sidebar_archives);
        self.retire_registered_archives(&old);
        for (name, required) in [
            (format!("sidec{index:02}md.mix"), false),
            (format!("sidec{index:02}.mix"), true),
            (format!("sidenc{index:02}.mix"), false),
        ] {
            let mounted = self.mount_named_archive(&name, false)?;
            if mounted {
                self.active_sidebar_archives.push(name);
            } else if required {
                return Ok(false);
            }
        }
        //5352E3 ->72F350 ->730400 ->5B4270. The duplicate SIDEBAR
        // removal is native order, not a second independent cache owner.
        let mut cache = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for name in SIDEBAR_RETIRED_PALETTES {
            cache.remove(&mix_hash(name));
        }
        Ok(true)
    }

    fn retire_registered_archives(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut retained = Vec::with_capacity(self.archives.len());
        for archive in self.archives.drain(..) {
            if names
                .iter()
                .any(|name| archive_name_matches(&archive.name, name))
            {
                self.archive_catalog.push(archive);
            } else {
                retained.push(archive);
            }
        }
        self.archives = retained;
        self.rebuild_indexes();
    }

    /// Retail provenance: theater archive-group lifecycle — `Init_Theater` @ `0x005349C0`.
    ///
    /// The previous group is destroyed, every optional slot is attempted in
    /// caller order, successful slots are retained, and an unchanged theater
    /// identity is a no-op.
    pub fn activate_theater_archives(
        &mut self,
        theater_name: &str,
        archive_names: &[&str],
    ) -> Result<(), AssetError> {
        if self
            .active_theater
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(theater_name))
        {
            return Ok(());
        }

        if !self.active_theater_archives.is_empty() {
            let old_names = std::mem::take(&mut self.active_theater_archives);
            self.retire_registered_archives(&old_names);
        }

        for &name in archive_names {
            match self.mount_named_archive(name, false) {
                Ok(true) => self.active_theater_archives.push(name.to_string()),
                Ok(false) => {}
                Err(err) => {
                    log::warn!("Theater {theater_name}: skipping optional archive {name}: {err}");
                }
            }
        }
        self.active_theater = Some(theater_name.to_string());
        Ok(())
    }

    /// Prepare a replacement world without leaving the outgoing world's
    /// current-resolution search list pointed at another theater on error.
    /// Native Load67E440 is not globally atomic; this is VERA's candidate
    /// admission policy. Resident archive bytes and the explicitly process-
    /// sticky LoadFileFromMIX cache survive both outcomes.
    pub fn prepare_saved_load<T, E>(
        &mut self,
        prepare: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let previous = SavedLoadLookupAuthority {
            pinned_names: self.pinned_names.clone(),
            archives: self.archives.clone(),
            active_theater: self.active_theater.clone(),
            active_theater_archives: self.active_theater_archives.clone(),
            active_sidebar_archives: self.active_sidebar_archives.clone(),
        };
        let previous_sidebar_cache: Vec<_> = {
            let cache = self
                .mix_file_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            SIDEBAR_RETIRED_PALETTES
                .iter()
                .map(|name| {
                    let key = mix_hash(name);
                    (key, cache.get(&key).cloned())
                })
                .collect()
        };
        let result = prepare(self);
        if result.is_err() {
            // Keep newly opened files resident but remove their registration.
            // Restored registrations use the exact prior bytes, even if an
            // attempted remount selected another backing file of the same name.
            for archive in std::mem::take(&mut self.archives) {
                if !previous.archives.iter().any(|old| old.name == archive.name)
                    && !self
                        .archive_catalog
                        .iter()
                        .any(|cached| cached.name == archive.name)
                {
                    self.archive_catalog.push(archive);
                }
            }
            self.archive_catalog
                .retain(|cached| !previous.archives.iter().any(|old| old.name == cached.name));
            self.pinned_names = previous.pinned_names;
            self.archives = previous.archives;
            self.active_theater = previous.active_theater;
            self.active_theater_archives = previous.active_theater_archives;
            {
                self.active_sidebar_archives = previous.active_sidebar_archives;
                let mut cache = self
                    .mix_file_cache
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                for (key, value) in previous_sidebar_cache {
                    if let Some(value) = value {
                        cache.insert(key, value);
                    } else {
                        cache.remove(&key);
                    }
                }
            }
            self.rebuild_indexes();
        }
        result
    }

    /// Load every additional top-level `.mix` file present in the RA2 directory.
    ///
    /// This is meant for tooling. Runtime code does not call it.
    pub fn load_all_disk_mixes(&mut self) -> Result<usize, AssetError> {
        let mut paths: Vec<PathBuf> = crate::util::file_system::read_dir(&self.ra2_dir)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                crate::util::file_system::is_file(&path)
                    && path
                        .extension()
                        .and_then(OsStr::to_str)
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mix"))
            })
            .collect();
        paths.sort_by(|a, b| {
            a.file_name()
                .unwrap_or_default()
                .cmp(b.file_name().unwrap_or_default())
        });

        let mut loaded_count = 0usize;
        for path in paths {
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if self.archive_is_known(file_name) {
                continue;
            }

            let archive = match MixArchive::load(&path) {
                Ok(archive) => archive,
                Err(err) => {
                    log::debug!("Skipping {}: {}", path.display(), err);
                    continue;
                }
            };
            log::info!(
                "Loaded extra disk archive {} ({} entries)",
                file_name,
                archive.entry_count()
            );
            self.append_registered_archive(NamedArchive {
                name: file_name.to_string(),
                archive,
            });
            loaded_count += 1;
        }
        if loaded_count > 0 {
            self.catalog_named_nested_archives();
        }

        Ok(loaded_count)
    }

    /// Retail provenance: Append-before-tail registration — `MixFileClass` registered constructor @ `0x005B3C20`.
    fn append_registered_archive(&mut self, named: NamedArchive) {
        let archive_index = self.archives.len();
        index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        log::info!(
            "Registered {} at priority {} ({} entries)",
            named.name,
            archive_index,
            named.archive.entry_count()
        );
        self.archives.push(named);
        #[cfg(target_os = "horizon")]
        HORIZON_STARTUP_ARCHIVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(super) fn mount_native_map_media(
        &mut self,
        mode: MediaArchiveMode,
    ) -> Result<(), AssetError> {
        self.mount_startup_map_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    pub(super) fn mount_startup_map_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let maps = &archives.map_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                self.mount_reported_archive(&format!("{maps}{number:02}.mix"), policy)?;
                self.mount_startup_archive(&format!("maps{number:02}.mix"), false, policy)?;
            }
            MediaArchiveMode::CdWildcard => {
                let wildcard = format!("{}*.MIX", maps.to_ascii_uppercase());
                let result = (|| {
                    let md = self.mount_wildcard_archives(None, maps)?;
                    if !md.matched {
                        // This is the native fallback branch. Active YR then
                        // fails its required-MD global check; see
                        // `mount_reported_archive` for why VERA continues.
                        self.mount_wildcard_archives(None, "maps")?;
                    }
                    if !md.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: wildcard.clone(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&wildcard, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn mount_native_movie_media(
        &mut self,
        mode: MediaArchiveMode,
    ) -> Result<(), AssetError> {
        self.mount_startup_movie_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    pub(super) fn mount_startup_movie_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let movmd = &archives.movie_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                if !self.mount_startup_archive(&format!("{movmd}{number:02}.mix"), false, policy)? {
                    self.mount_reported_archive(&format!("movies{number:02}.mix"), policy)?;
                }
            }
            MediaArchiveMode::CdWildcard => {
                // Retail starts with root MOVMD, then each successful raw-file
                // probe overwrites the selected wildcard in this exact order.
                let upper = movmd.to_ascii_uppercase();
                let (md01, md03) = (format!("{upper}01.MIX"), format!("{upper}03.MIX"));
                let (sub01, sub03) = (format!("MIXFILES/{md01}"), format!("MIXFILES/{md03}"));
                let mut directory = None;
                let mut family = movmd.as_str();
                for (probe, selected_directory, selected_family) in [
                    ("MOVIES01.MIX", None, "movies"),
                    ("MIXFILES/MOVIES01.MIX", Some("MIXFILES"), "movies"),
                    (md01.as_str(), None, movmd.as_str()),
                    (sub01.as_str(), Some("MIXFILES"), movmd.as_str()),
                    (md03.as_str(), None, movmd.as_str()),
                    (sub03.as_str(), Some("MIXFILES"), movmd.as_str()),
                ] {
                    if self.raw_relative_file_available(probe) {
                        directory = selected_directory;
                        family = selected_family;
                    }
                }

                let name = if family == movmd.as_str() {
                    format!("{upper}*.MIX")
                } else {
                    "MOVIES*.MIX".to_string()
                };
                let result = (|| {
                    let mut mounted = self.mount_wildcard_archives(directory, family)?;
                    if !mounted.matched {
                        mounted = self.mount_wildcard_archives(None, "movies")?;
                    }
                    if !mounted.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: name.to_string(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&name, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn mount_wildcard_archives(
        &mut self,
        relative_directory: Option<&str>,
        family_prefix: &str,
    ) -> Result<WildcardMount, AssetError> {
        // Init_Mix_Files' CD search (`0x0047AF70`, FindFirstFileA at
        // `0x0047AFCF`/`0x0047B08A`) registers each match as it is listed.
        // VERA: with a mod, the listing is the one the installation's folder
        // would give with the mod's files copied on top.
        let directories: Vec<PathBuf> = [Some(self.ra2_dir.as_path()), self.mod_dir.as_deref()]
            .into_iter()
            .flatten()
            .map(|root| {
                relative_directory
                    .map_or_else(|| root.to_path_buf(), |relative| root.join(relative))
            })
            .collect();
        let entries = match crate::util::case_insensitive_path::native_listing_over(&directories) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(WildcardMount::default());
            }
            Err(err) => return Err(err.into()),
        };

        let mut result = WildcardMount::default();
        for path in entries {
            if !retail_enumerated_file(&path) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if !mix_wildcard_family_matches(file_name, family_prefix) {
                continue;
            }
            // `-ra2` reads only the base archive family. A broad prefix such
            // as `maps` also matches YR members (`mapsmd03`, `mapsmo03`); skip
            // those so they cannot enter the search path ahead of RA2 data.
            if crate::util::ra2_launch::enabled() && is_md_startup_archive(file_name) {
                log::debug!("-ra2: skipping md wildcard archive {file_name}");
                continue;
            }

            let first_match = !result.matched;
            result.matched = true;
            let display_name = relative_directory
                .map(|relative| format!("{relative}\\{file_name}"))
                .unwrap_or_else(|| file_name.to_string());
            let registered = self.try_register_disk_archive(&path, &display_name);
            if first_match {
                result.first_registered = registered;
            }
        }
        Ok(result)
    }

    fn try_register_disk_archive(&mut self, path: &Path, display_name: &str) -> bool {
        if self.archive_is_known(display_name) {
            return true;
        }
        let archive = match MixArchive::load(path) {
            Ok(archive) => archive,
            Err(err) => {
                log::debug!("Skipping media archive {}: {}", path.display(), err);
                return false;
            }
        };
        self.append_registered_archive(NamedArchive {
            name: display_name.to_string(),
            archive,
        });
        true
    }

    fn raw_relative_file_available(&self, relative: &str) -> bool {
        self.install_roots()
            .any(|root| retail_enumerated_file(&root.join(relative)))
    }

    pub(super) fn record_archive_issue(
        name: &str,
        required: bool,
        error: AssetError,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        match policy {
            StartupArchivePolicy::Inspect(issues) => {
                issues.push(ArchiveIssue {
                    name: name.to_owned(),
                    required,
                    detail: error.to_string(),
                });
                Ok(())
            }
            StartupArchivePolicy::OptionalWarnings if !required => {
                // Install warnings must remain optional when the game starts.
                // The test-only FailFast policy keeps the strict media gate.
                log::warn!("Skipping unavailable optional archive {name}: {error}");
                Ok(())
            }
            _ => Err(error),
        }
    }

    /// Registers a CnCNet client's archives and hands back its `ares.mix`,
    /// whose slot comes later.
    pub(super) fn append_client_archives(&mut self, client: ClientArchives) -> MixArchive {
        for (name, archive) in [
            ("ra2mode.mix", client.ra2mode),
            ("cncnet.mix", Some(client.cncnet)),
        ] {
            if let Some(archive) = archive {
                self.append_registered_archive(NamedArchive {
                    name: name.into(),
                    archive,
                });
            }
        }
        client.ares
    }

    /// WinMain's LANGMD.MIX, then the RA2 LANGUAGE.MIX fallback.
    pub(super) fn mount_language_archives(
        &mut self,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        self.mount_startup_archive("langmd.mix", false, policy)?;
        self.mount_startup_archive("language.mix", false, policy)?;
        Ok(())
    }

    /// Init_Base_Mix_Files 0x005301A0: every expansion slot in descending
    /// order, then the masters and their cache and local archives, with
    /// `ares.mix` between them for an Ares game (`ares`).
    pub(super) fn mount_base_mix_files(
        &mut self,
        ares: bool,
        client_ares: Option<MixArchive>,
        archive_names: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        // The CnCNet client's Red Alert 2 mode skips the expansions and swaps
        // the two local archives.
        let (expansions, locals) = if self.keeps_md_order {
            (0..0, ["local.mix", "localmd.mix"])
        } else {
            (0..100, ["localmd.mix", "local.mix"])
        };
        for index in expansions.rev() {
            self.mount_startup_archive(
                &format!("{}{index:02}.mix", archive_names.expansion_prefix),
                false,
                policy,
            )?;
        }
        // Ares Load_Bootstrap_AresMIX (hook 0x0053029E, Ares::InitOwnResources)
        // constructs ares.mix once the expansion probe ends, before the
        // RA2MD.MIX constructor call at 0x005302AA, so it resolves after every
        // expansion and ahead of the masters. A missing file is skipped.
        if let Some(archive) = client_ares {
            self.append_registered_archive(NamedArchive {
                name: "ares.mix".into(),
                archive,
            });
        } else if ares {
            self.mount_startup_archive("ares.mix", false, policy)?;
        }
        for name in MASTER_ARCHIVES {
            self.mount_startup_archive(name, true, policy)?;
        }
        for name in ["cachemd.mix", "cache.mix"].into_iter().chain(locals) {
            self.mount_startup_archive(name, true, policy)?;
        }
        Ok(())
    }

    /// `-ra2` mounts the base member of each retail archive pair first so its
    /// resources win first-match, then mounts the MD members as a fallback
    /// layer. This is startup-only: direct/on-demand lookups of an md name
    /// still resolve, so explicit diagnostics are unaffected.
    fn skip_md_for_ra2(&self, name: &str) -> bool {
        !self.keeps_md_order && crate::util::ra2_launch::enabled() && is_md_startup_archive(name)
    }

    /// Append the deferred MD archives after the whole base stack is mounted.
    /// `lookup_index` uses `or_insert`, so a base entry already seen keeps its
    /// slot and an MD archive only fills names the RA2 side could not supply —
    /// shell art (pointers, buttons, PALs, rank insignia) the YR install keeps
    /// exclusively in its MD masters. Data still comes from the non-md INI
    /// roots (rules.ini/ra2.csf/BATTLE.INI), independent of this order.
    pub(super) fn mount_deferred_md_archives(&mut self) {
        if self.deferred_md_archives.is_empty() {
            return;
        }
        let deferred = std::mem::take(&mut self.deferred_md_archives);
        for name in deferred {
            match self.mount_named_archive(&name, false) {
                Ok(mounted) => log::debug!("-ra2: mounted md fallback archive {name}: {mounted}"),
                Err(error) => log::debug!("-ra2: could not mount md fallback {name}: {error}"),
            }
        }
    }

    pub(super) fn mount_startup_archive(
        &mut self,
        name: &str,
        required: bool,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        if self.skip_md_for_ra2(name) {
            // Keep the MD member for the deferred fallback pass instead of
            // dropping it. De-duplicate: the same name can be probed twice.
            if !self.deferred_md_archives.iter().any(|n| n == name) {
                self.deferred_md_archives.push(name.to_string());
            }
            return Ok(false);
        }
        match self.mount_named_archive(name, required) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, required, error, policy)?;
                Ok(false)
            }
        }
    }

    /// VERA extension: retail's Init_Mix_Files refuses to start without its map
    /// and movie media. Retail copies hold only scenarios and movies: the lists
    /// skip a missing map, a movie is skipped, and choosing a campaign mission
    /// without its map returns to the menu. So VERA starts without them. Unlike
    /// a silent optional probe, absence reaches the install check and log.
    pub(super) fn mount_reported_archive(
        &mut self,
        name: &str,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        match self.mount_named_archive(name, true) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, false, error, policy)?;
                Ok(false)
            }
        }
    }

    /// Where [`Self::mount_named_archive`] finds `name`, in its order: already
    /// registered, a loose file, the catalogued nested copy, else the first
    /// registered archive whose entry of that name it parses as a MIX.
    pub(super) fn locate_named_archive(&self, name: &str) -> Option<NamedArchiveLocation> {
        if self
            .archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Registered);
        }
        if let Some(path) = self.loose_path(name) {
            return Some(NamedArchiveLocation::Loose(path.to_path_buf()));
        }
        if let Some(position) = self
            .archive_catalog
            .iter()
            .position(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Catalogued(position));
        }
        self.lookup_location_for_name(name)
            .map(|location| NamedArchiveLocation::Nested {
                parent_index: location.archive_index,
                entry_id: location.entry_id,
            })
    }

    pub(super) fn mount_named_archive(
        &mut self,
        name: &str,
        required: bool,
    ) -> Result<bool, AssetError> {
        match self.locate_named_archive(name) {
            Some(NamedArchiveLocation::Registered) => Ok(true),
            Some(NamedArchiveLocation::Loose(disk_path)) => {
                let archive = MixArchive::load(&disk_path)?;
                if let Some(position) = self
                    .archive_catalog
                    .iter()
                    .position(|catalogued| archive_name_matches(&catalogued.name, name))
                {
                    self.archive_catalog.remove(position);
                }
                self.append_registered_archive(NamedArchive {
                    name: name.to_string(),
                    archive,
                });
                Ok(true)
            }
            Some(NamedArchiveLocation::Catalogued(position)) => {
                let archive = self.archive_catalog.remove(position);
                self.append_registered_archive(archive);
                Ok(true)
            }
            Some(NamedArchiveLocation::Nested {
                parent_index,
                entry_id,
            }) => {
                let parent_name = self.archives[parent_index].name.clone();
                let archive = self.archives[parent_index]
                    .archive
                    .nested_archive_by_id(entry_id)?
                    .ok_or_else(|| AssetError::AssetNotFound {
                        name: name.to_string(),
                    })?;
                self.append_registered_archive(NamedArchive {
                    name: format!("{parent_name} -> {name}"),
                    archive,
                });
                Ok(true)
            }
            None if required => Err(AssetError::AssetNotFound {
                name: name.to_string(),
            }),
            None => {
                log::debug!("{name} not found (optional, skipping)");
                Ok(false)
            }
        }
    }

    pub(super) fn catalog_named_nested_archives(&mut self) {
        let mut discovered = Vec::new();

        for parent in &self.archives {
            for &nested_name in KNOWN_NESTED_MIX_NAMES {
                if self.archive_is_known(nested_name)
                    || discovered.iter().any(|archive: &NamedArchive| {
                        archive_name_matches(&archive.name, nested_name)
                    })
                {
                    continue;
                }

                let entry_id = mix_hash(nested_name);
                let Ok(Some(archive)) = parent.archive.nested_archive_by_id(entry_id) else {
                    continue;
                };
                if archive.entry_count() == 0 {
                    continue;
                }
                discovered.push(NamedArchive {
                    name: format!("{} -> {nested_name}", parent.name),
                    archive,
                });
            }
        }

        if !discovered.is_empty() {
            log::info!(
                "Catalogued {} unregistered named nested archives",
                discovered.len()
            );
            self.archive_catalog.extend(discovered);
        }
    }

    /// Register one loose YRO at its native scenario-enumeration point.
    ///
    /// `SessionClass__ScanMultiplayerMapFiles @ 0x00699980` performs this
    /// registration before deriving and opening the archive's embedded PKT.
    pub fn register_loose_yro_archive(&mut self, path: &Path) -> Result<bool, AssetError> {
        if !retail_enumerated_file(path)
            || !path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("yro"))
        {
            return Ok(false);
        }
        let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
            return Ok(false);
        };
        if self.archive_is_known(file_name) {
            return Ok(true);
        }

        let archive = MixArchive::load(path)?;
        self.append_registered_archive(NamedArchive {
            name: file_name.to_string(),
            archive,
        });
        Ok(true)
    }

    fn archive_is_known(&self, name: &str) -> bool {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .any(|archive| archive_name_matches(&archive.name, name))
    }
}

fn mix_wildcard_family_matches(file_name: &str, family_prefix: &str) -> bool {
    let path = Path::new(file_name);
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mix"))
        && path
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                stem.get(..family_prefix.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(family_prefix))
            })
}
