//! Installation discovery, mod/extension policy, and startup archive
//! construction for [`AssetStore`].

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::assets::client_install::ClientInstall;
use crate::assets::error::AssetError;
use crate::assets::mod_definition::{ModDefinition, ResourceConfig};
use crate::assets::{mod_filenames, numbered_mod_resources};
use crate::util::archive_names::ArchiveNames;
use crate::util::content_crypt;
use crate::util::ini_roots::{IniProfile, IniRootConfig};

use super::lookup::archive_name_matches;
use super::mounting::MASTER_ARCHIVES;
use super::{AssetStore, ClientArchives, MediaArchiveMode, ResolvedAssetFile, RoomIniSources};

/// Original Red Alert 2 mode (`-ra2`) mounts only the base, non-md member of
/// each retail archive pair. Active YR registers both members with the md one
/// first, so its data wins; RA2 never shipped the md members and reads the base
/// names instead. This predicate decides which of the two a startup mount is
/// allowed to register. It does not touch on-demand lookups: an explicitly
/// requested name is still resolvable, this only shapes the startup stack.
///
/// A name is "md" when its stem ends in `md` before an optional numeric suffix
/// (e.g. `ra2md`, `expandmd01`, `sidec02md`, `isogenmd`). Base counterparts are
/// `ra2`, `expand01`, `sidec02`, `isogen`. `langmd` maps to `language`, handled
/// separately below because it is not a simple suffix trim.
pub fn is_md_startup_archive(name: &str) -> bool {
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_ascii_lowercase();
    // Strip a trailing numeric slot so expandmd01/sidec02md are recognised.
    let core = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    core.ends_with("md") && core.len() > 2
}

/// One startup archive that an install inspection could not mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveIssue {
    pub name: String,
    pub required: bool,
    pub detail: String,
}

pub(super) enum StartupArchivePolicy<'a> {
    OptionalWarnings,
    Inspect(&'a mut Vec<ArchiveIssue>),
    #[cfg(test)]
    FailFast,
}

/// Whether `dir` is a Yuri's Revenge install folder: it holds both master
/// archives, however the install spells their case. A folder chooser checks
/// this before any archive is opened.
pub fn holds_master_archives(dir: &Path) -> bool {
    MASTER_ARCHIVES
        .iter()
        .all(|name| crate::util::case_insensitive_path::find(dir, name).is_some())
}

/// Use the selected folder's authored loader settings when it has them.
/// Otherwise recognize a classic RA2 folder by its files, or a launcher
/// folder by its client catalog, then apply its static YR filename declarations.
pub fn mod_resources(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
) -> Result<ResourceConfig, String> {
    mod_resources_for_media(dir, definition, base, MediaArchiveMode::STOCK_DIGITAL)
}

/// Resolve the selected mod for the same numbered or CD media branch that
/// will mount its map and movie archives.
pub fn mod_resources_for_media(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
    media_mode: MediaArchiveMode,
) -> Result<ResourceConfig, String> {
    let mut resources = definition.resources(base);
    resources.mod_folder = Some(dir.clone());
    if definition.declares_loading() {
        return Ok(resources);
    }
    let (client, dlls) = ClientInstall::read_with_resource_dlls(dir)?;
    if let Some(client) = client {
        let has_file = |name| {
            crate::util::case_insensitive_path::find(dir, name)
                .is_some_and(crate::util::file_system::is_file)
        };
        // The Windows launcher uses this pair to inject the extension. Its
        // presence selects VERA's own Ares reader, with no executable load.
        resources.requires_ares = has_file("ares.dll") && has_file("ares.dll.inj");
        resources.client_install = Some(Arc::new(client));
    } else if base.profile != IniProfile::Custom && numbered_mod_resources::uses_classic_ra2(dir)? {
        // This mod uses the original game's file family. Missing members
        // come from the same RA2 family in the normal installation VFS.
        let ini = &mut resources.ini;
        ini.profile = IniProfile::Custom;
        ini.rules = Some("rules.ini".into());
        ini.art = Some("art.ini".into());
        ini.ai = Some("ai.ini".into());
        ini.modes.get_or_insert_with(|| "mpmodes.ini".into());
        ini.map_catalog.get_or_insert_with(|| "missions.pkt".into());
        resources.archives.expansion_prefix = "expand".into();
        resources.archives.multiplayer = "multi.mix".into();
    }
    if base.profile != IniProfile::Ra2 && !crate::util::ra2_launch::enabled() {
        mod_filenames::apply(dir, &dlls, &mut resources, media_mode)?;
    }
    Ok(resources)
}

impl<Room: RoomIniSources> AssetStore<Room> {
    pub fn client_install(&self) -> Option<&ClientInstall> {
        self.client_install.as_deref()
    }

    /// Keep the selected package's files and catalog for the manager's lifetime.
    pub fn with_mod_sources(mut self, config: &ResourceConfig) -> Self {
        if let Some(folder) = &config.mod_folder {
            self.mod_dir = Some(folder.clone());
        }
        self.client_install = config.client_install.clone();
        self
    }

    /// Bind the same resolved mod inputs in startup, probes and asset tools.
    pub fn with_resource_config(self, config: &ResourceConfig) -> Result<Self, AssetError> {
        self.with_mod_sources(config).with_ini_roots(&config.ini)
    }

    /// Consume a newly assembled provider, then freeze one root choice before
    /// consumers receive it. This never mounts an archive or changes a winner.
    pub fn with_ini_roots(
        mut self,
        config: &crate::util::ini_roots::IniRootConfig,
    ) -> Result<Self, AssetError> {
        self.ini_roots = config
            .resolve(|name| {
                self.resolve_ref(name)
                    .is_some_and(|source| !source.bytes.is_empty())
            })
            .map_err(|detail| AssetError::ParseError {
                format: "INI root selection".into(),
                detail,
            })?;
        log::info!("Selected INI roots: {:?}", self.ini_roots);
        Ok(self)
    }

    /// Recovery preserves the already resolved names, not a fresh Auto probe.
    pub fn with_selected_ini_roots(mut self, roots: crate::util::ini_roots::IniRoots) -> Self {
        self.ini_roots = roots;
        self
    }

    pub fn ini_roots(&self) -> &crate::util::ini_roots::IniRoots {
        self.room_inis
            .as_ref()
            .and_then(|room| room.gameplay_roots())
            .unwrap_or(&self.ini_roots)
    }

    /// The configured installation, including while a network match is using an official release.
    pub fn installed_ini_roots(&self) -> &crate::util::ini_roots::IniRoots {
        &self.ini_roots
    }

    pub fn archive_names(&self) -> &ArchiveNames {
        &self.archive_names
    }

    /// Whether this game overlays a selected mod on the installation.
    pub fn mod_selected(&self) -> bool {
        self.mod_dir.is_some()
    }

    /// VERA: whether `file`, a file in the game folder by name (a loose file
    /// or an archive, `retail_sources::game_folder_file`), is read from the
    /// selected mod's folder rather than the installation's.
    pub fn from_mod_folder(&self, file: &str) -> bool {
        self.mod_loose_asset(file).is_some()
    }

    /// VERA: whether the copy of `name` the game reads ([`Self::resolve_ref`])
    /// is the selected mod's: a loose file in its folder, or a file inside an
    /// archive read from there.
    pub fn mod_supplies(&self, name: &str) -> bool {
        let Some(folder) = self.mod_dir() else {
            return false;
        };
        match self.resolve_file(name) {
            Some(ResolvedAssetFile::Loose { path, .. }) => path.starts_with(folder),
            Some(ResolvedAssetFile::Mix(_)) => self
                .lookup_asset_entry(name)
                .and_then(|(named, _)| named.archive.container_path())
                .is_some_and(|path| path.starts_with(folder)),
            None => false,
        }
    }

    /// Whether any loaded archive or loose asset in this manager is encrypted
    /// (`content_crypt`). Checks mounted/nested archives and already-snapshotted
    /// loose files in memory, plus unread loose files owned by the active mod.
    pub fn has_encrypted_content(&self) -> bool {
        if self
            .archives
            .iter()
            .chain(&self.archive_catalog)
            .any(|named| named.archive.is_decrypted())
        {
            return true;
        }
        let mod_root = self.mod_dir.as_deref();
        self.loose_files
            .values()
            .any(|asset| match asset.bytes.get() {
                Some(Some(snapshot)) => snapshot.encrypted,
                Some(None) => false,
                None => {
                    mod_root.is_some_and(|root| asset.path.starts_with(root))
                        && content_crypt::file_is_encrypted(&asset.path)
                }
            })
    }

    /// Whether `name` resolves to a file the game decrypted (an encrypted
    /// mod's, [`content_crypt`]): its plaintext must not leave this machine.
    pub fn from_encrypted_file(&self, name: &str) -> bool {
        if let Some(asset) = self.loose_asset(name) {
            match asset.bytes.get() {
                Some(Some(snapshot)) => return snapshot.encrypted,
                // An unreadable loose file fell through to the archive.
                Some(None) => {}
                None => return content_crypt::file_is_encrypted(&asset.path),
            }
        }
        self.lookup_asset_entry(name)
            .is_some_and(|(named, _)| named.archive.is_decrypted())
    }

    /// Read a loose file from the selected mod using the asset catalogue's
    /// case-insensitive lookup. Ambiguous spellings, unreadable files and
    /// oversized files are errors.
    pub fn read_mod_file_bounded(
        &self,
        name: &str,
        maximum: usize,
    ) -> Result<Option<Arc<[u8]>>, AssetError> {
        let Some(asset) = self.mod_loose_asset(name) else {
            return Ok(None);
        };
        // Room agreement ignores ASCII case. If two spellings exist, the
        // same digest can cover different bytes at the winning spelling.
        if asset.case_collision {
            return Err(AssetError::AmbiguousLooseName {
                name: name.to_owned(),
            });
        }
        asset
            .read(Some(maximum))
            .map(|snapshot| Some(snapshot.bytes))
    }

    /// The selected overlay for this provider, including asset tools that do
    /// not install the desktop process's global mod choice.
    pub fn mod_dir(&self) -> Option<&Path> {
        self.mod_dir.as_deref()
    }

    /// Whether this game is an Ares game (`rules::ares_switch`): the player's
    /// Ares setting is On, or, set to Auto, the selected mod mounted Ares's
    /// `ares.mix`, its own copy or the installation's. With no mod selected,
    /// Auto ignores it; Off never mounts it. Such a game's files take the
    /// forms an Ares launch gives them: the appended audio bags and the
    /// supplemental string tables.
    pub fn ships_ares(&self) -> bool {
        use crate::util::ares_launch::AresSetting;
        match self.ares_setting {
            AresSetting::On => true,
            AresSetting::Off => false,
            AresSetting::Auto => self.ares_mix_mounted(),
        }
    }

    /// Whether `ares.mix` is mounted: the file itself, whatever the setting.
    pub fn ares_mix_mounted(&self) -> bool {
        self.archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, "ares.mix"))
    }

    /// The player's Ares setting this game opened with.
    pub fn ares_setting(&self) -> crate::util::ares_launch::AresSetting {
        self.ares_setting
    }

    /// The player's Kratos setting this game opened with.
    pub fn kratos_setting(&self) -> crate::util::kratos_launch::KratosSetting {
        self.kratos_setting
    }

    /// The player's NPatch setting this game opened with.
    pub fn npatch_setting(&self) -> crate::util::npatch_launch::NpatchSetting {
        self.npatch_setting
    }

    /// The player's Phobos setting this game opened with.
    pub fn phobos_setting(&self) -> crate::util::phobos_launch::PhobosSetting {
        self.phobos_setting
    }

    /// Read the launch's Kratos setting before the game's rules are selected.
    /// A launch does this once, from the Options profile, as it sets the Ares
    /// setting when it opens its archives.
    pub fn set_kratos_setting(&mut self, setting: crate::util::kratos_launch::KratosSetting) {
        self.kratos_setting = setting;
    }

    /// Read the launch's NPatch setting before the game's rules are selected.
    pub fn set_npatch_setting(&mut self, setting: crate::util::npatch_launch::NpatchSetting) {
        self.npatch_setting = setting;
    }

    /// Read the launch's Phobos setting before the game's rules are selected.
    pub fn set_phobos_setting(&mut self, setting: crate::util::phobos_launch::PhobosSetting) {
        self.phobos_setting = setting;
    }

    /// Whether the Ares setting Auto mounts `ares.mix` for this game: a mod
    /// is selected and has one in reach, its own or the installation's. With
    /// it On opens the game Auto opens, and Off another
    /// (`AresSetting::where_it_decides`).
    pub fn auto_mounts_ares(&self) -> bool {
        self.mod_selected() && self.loose_path("ares.mix").is_some()
    }

    /// Make this the game the launch plays: its [`Self::ships_ares`] answer
    /// becomes the launch's (`util::ares_launch`), which a thread outside
    /// every reading scope loads its INIs by, as Ares.dll patches a whole
    /// launch. A launch's entry point calls it once the game's archives are
    /// open (the game, the probe and random-map commands, the asset tool),
    /// and so does the rebuild of the game's manager; a manager opened for a
    /// test or a read-only INI probe stays out of it.
    pub fn open_for_play(&self) {
        crate::util::ares_launch::open_for_play(self.ships_ares());
    }

    /// Read-only INI tooling without a complete retail installation. No game
    /// archives are implicitly registered; the probe may explicitly use the
    /// existing load_all_disk_mixes widening. Not a gameplay constructor.
    pub fn from_ini_probe_root(ra2_dir: &Path) -> Result<Self, AssetError> {
        Self::from_roots(ra2_dir, None)
    }

    pub(super) fn from_roots(ra2_dir: &Path, mod_dir: Option<&Path>) -> Result<Self, AssetError> {
        let mut loose_files = Self::open_loose_root(ra2_dir)?;
        if let Some(mod_dir) = mod_dir {
            // Archives are found through this catalogue too
            // (`mount_named_archive`), so a mod's `expandmd50.mix` mounts where
            // the installation's would.
            for (name, mut asset) in Self::open_loose_root(mod_dir)? {
                asset.installation_copy = loose_files.remove(&name).map(Box::new);
                loose_files.insert(name, asset);
            }
        }
        Ok(Self {
            archives: Vec::new(),
            deferred_md_archives: Vec::new(),
            keeps_md_order: false,
            archive_catalog: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            room_inis: None,
            loose_files,
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: ra2_dir.to_path_buf(),
            mod_dir: mod_dir
                .map(|dir| crate::util::mod_package::ModFolder::loose(dir.to_path_buf())),
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            phobos_setting: Default::default(),
            pinned_names: None,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_ini_probe_root(ra2_dir).expect("open loose test root");
        manager.select_audio_pair();
        manager
    }

    /// [`Self::from_loose_root_for_test`] with a selected mod's loose folder
    /// read on top, as [`Self::with_mod`] reads one ([`Self::mod_selected`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_roots_with_mod_for_test(ra2_dir: &Path, mod_dir: &Path) -> Self {
        let mut manager = Self::from_roots(ra2_dir, Some(mod_dir)).expect("open loose test roots");
        manager.select_audio_pair();
        manager
    }

    /// [`Self::from_loose_root_for_test`], opened with the player's Ares
    /// setting On, so it is an Ares game ([`Self::ships_ares`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_with_ares_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_loose_root_for_test(ra2_dir);
        manager.ares_setting = crate::util::ares_launch::AresSetting::On;
        manager
    }

    /// Load the core runtime archive stack for one native media-selection mode.
    pub fn new(ra2_dir: &Path, media_mode: MediaArchiveMode) -> Result<Self, AssetError> {
        Self::with_mod(ra2_dir, None, media_mode)
    }

    /// VERA: [`AssetStore::new`] with a mod folder's files read as if they
    /// had been copied on top of `ra2_dir`. gamemd has one folder; a mod made
    /// to be copied into it resolves the same from its own folder. Only a
    /// selected mod mounts `ares.mix`; with no mod selected it stays unused.
    pub fn with_mod(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
    ) -> Result<Self, AssetError> {
        Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::OptionalWarnings,
            None,
        )
    }

    /// VERA: [`AssetStore::with_mod`] under the player's Ares setting
    /// (`util::ares_launch::AresSetting`), which can make the game an Ares
    /// game, or not, whatever its mod ships. `archive_names` selects names
    /// for the existing native archive slots without changing their order.
    /// Opening a manager does not make it the launch's game: a launch says so
    /// with [`Self::open_for_play`].
    pub fn with_mod_and_ares(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
    ) -> Result<Self, AssetError> {
        let manager = Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            ares_setting,
            archive_names,
            StartupArchivePolicy::OptionalWarnings,
            None,
        )?;
        if ares_setting == crate::util::ares_launch::AresSetting::On && !manager.ares_mix_mounted()
        {
            log::warn!(
                "The Ares setting is On, but no ares.mix was found: the game reads the Ares way \
                 without Ares' own archive"
            );
        }
        Ok(manager)
    }

    /// Inspect the ordinary startup stack while retaining readable archives for
    /// resource diagnostics. Missing optional probes stay silent, except the
    /// map and movie media reported as optional issues. The partial
    /// manager is diagnostic only: ordinary startup still stops on required
    /// failures, while unreadable optional archives are logged and skipped.
    pub fn inspect_install(
        ra2_dir: &Path,
        media_mode: MediaArchiveMode,
    ) -> Result<(Self, Vec<ArchiveIssue>), AssetError> {
        let mut issues = Vec::new();
        let manager = Self::open_startup_archives(
            ra2_dir,
            None,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::Inspect(&mut issues),
            None,
        )?;
        Ok((manager, issues))
    }

    /// The installation as a CnCNet client starts it: the client's own
    /// archives ahead of every other one, `ra2mode.mix` first, and its
    /// `ares.mix` in the slot Ares gives it. Its Red Alert 2 mode is the YR
    /// program with some archives renamed, so the rest keep YR's order.
    pub fn with_client_archives(
        ra2_dir: &Path,
        media_mode: MediaArchiveMode,
        client: ClientArchives,
    ) -> Result<Self, AssetError> {
        Self::open_startup_archives(
            ra2_dir,
            None,
            media_mode,
            crate::util::ares_launch::AresSetting::On,
            &ArchiveNames::default(),
            StartupArchivePolicy::OptionalWarnings,
            Some(client),
        )
    }

    /// Init_Base_Mix_Files (0x005301A0) and Init_Mix_Files (0x00530460)
    /// retain their native slots and order. A mod may replace the stock
    /// EXPANDMD, MAPSMD, MULTIMD, THEMEMD and MOVMD names through data;
    /// the masters, other fixed names and native fallbacks stay the same.
    fn open_startup_archives(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
        mut policy: StartupArchivePolicy<'_>,
        client: Option<ClientArchives>,
    ) -> Result<Self, AssetError> {
        // `-ra2` selects the original RA2 archive family for every data slot:
        // maps, multiplayer, theme and movies all switch to the non-md names.
        // Mod-provided archive names are intentionally overridden in this mode
        // — a ra2 launch plays the base game, not a mod's md expansion stack.
        let ra2_names = ArchiveNames::ra2();
        let ra2_mode = crate::util::ra2_launch::enabled();
        let archive_names = if ra2_mode { &ra2_names } else { archive_names };
        // RA2 shipped movies/maps as a numbered family from the discs
        // (MOVIES01.., MAPS01..), not YR's single index-3 slot. The wildcard
        // mode mounts the whole family, so use it for a ra2 launch unless the
        // player explicitly asked for CD mode already (both are wildcards).
        let media_mode = if ra2_mode {
            MediaArchiveMode::CdWildcard
        } else {
            media_mode
        };
        archive_names
            .validate()
            .map_err(|detail| AssetError::ParseError {
                format: "archive names".into(),
                detail,
            })?;
        let mut manager = Self::from_roots(ra2_dir, mod_dir)?;
        manager.ares_setting = ares_setting;
        manager.archive_names = archive_names.clone();
        manager.keeps_md_order = ra2_mode && client.is_some();
        let client_ares = client.map(|client| manager.append_client_archives(client));

        // WinMain registers the YR language archive before the RA2 fallback,
        // and Init_Game later runs Init_Base_Mix_Files (0x0052BB64). Ares's
        // Expand_MIX_Reorg (hook 0x006BD7E3, before the LANGMD.MIX constructor
        // call at 0x006BD7EF) runs Init_Base_Mix_Files there instead, and
        // Expand_MIX_Deorg (0x0052BB64) skips Init_Game's call, so expansions
        // and the masters resolve ahead of LANGMD.MIX and LANGUAGE.MIX.
        // VERA's No mod choice ignores an installed ares.mix, so an Ares
        // installation can also play the original game. A selected mod may
        // supply it or inherit the installation's copy. Decide before any
        // mount: Ares changes source priority as well as INI parsing.
        // VERA: the player's Ares setting On mounts the installation's copy
        // with no mod selected too, and Off mounts none.
        let ares = match ares_setting {
            crate::util::ares_launch::AresSetting::Auto => manager.auto_mounts_ares(),
            crate::util::ares_launch::AresSetting::On => true,
            crate::util::ares_launch::AresSetting::Off => false,
        };
        if !ares {
            manager.mount_language_archives(&mut policy)?;
        }
        manager.mount_base_mix_files(ares, client_ares, archive_names, &mut policy)?;
        if ares {
            manager.mount_language_archives(&mut policy)?;
        }

        // AudioSystem__Init uses exactly one archive: the MD archive when
        // present, otherwise the base archive. The CnCNet client's Red Alert 2
        // mode names only the base one.
        if manager.keeps_md_order
            || !manager.mount_startup_archive("audiomd.mix", false, &mut policy)?
        {
            manager.mount_startup_archive("audio.mix", false, &mut policy)?;
        }

        manager.select_audio_pair();

        // Init_External_Cache_Local_Mixes @ 0x00530000 (Init_Game call at
        // 0x0052C307, after Init_Base_Mix_Files at 0x0052BB64 and before
        // Init_Mix_Files at 0x0052C59C): every `ECACHE*.MIX`, then every
        // `ELOCAL*.MIX`, registered as listed. A missing or unreadable one is
        // skipped (MixFileClass__Constructor @ 0x005B3C20 leaves it unlinked).
        manager.mount_wildcard_archives(None, "ecache")?;
        manager.mount_wildcard_archives(None, "elocal")?;

        // Init_Mix_Files constructs only these named core archives. Optional
        // constructors are allowed to fail exactly where retail does not gate
        // startup on their result.
        manager.mount_startup_archive("conqmd.mix", true, &mut policy)?;
        manager.mount_startup_archive("genermd.mix", false, &mut policy)?;
        manager.mount_startup_archive("generic.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogenmd.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogen.mix", false, &mut policy)?;
        manager.mount_startup_archive("conquer.mix", true, &mut policy)?;
        if !manager.keeps_md_order {
            manager.mount_startup_archive("cameomd.mix", true, &mut policy)?;
        }
        manager.mount_startup_archive("cameo.mix", true, &mut policy)?;

        manager.mount_startup_map_media(media_mode, archive_names, &mut policy)?;
        manager.mount_reported_archive(&archive_names.multiplayer, &mut policy)?;
        manager.mount_startup_archive(&archive_names.theme, false, &mut policy)?;
        // VERA presentation extension: native YR mounts THEME.MIX only when
        // THEMEMD.MIX is absent, and native RA2 never mounts THEMEMD.MIX. Keep
        // the active edition's theme archive first, then make the other
        // edition's music archive available behind it without displacing active
        // files (`thememd.mix` defers under `-ra2` via `skip_md_for_ra2`). Its
        // songs play only with Mix Edition Playlists
        // (`[VERA] MixEditionPlaylists=`, off by default).
        let other_theme = if ra2_mode { "thememd.mix" } else { "theme.mix" };
        manager.mount_startup_archive(other_theme, false, &mut policy)?;
        manager.mount_startup_movie_media(media_mode, archive_names, &mut policy)?;

        // `-ra2`: mount the deferred MD members only after the whole RA2 base
        // stack owns the first-match slots. Shell art absent from the base
        // archives is then filled from these, while the non-md INI roots keep
        // all game data on the original RA2 side.
        manager.mount_deferred_md_archives();

        // Loose YRO archives are deliberately absent here. Retail registers
        // each one during SessionClass scenario enumeration, immediately
        // before opening its embedded PKT, and retains that registered object.
        manager.catalog_named_nested_archives();
        log::info!(
            "Retail archive search order ({} registered archives, first match wins):",
            manager.archives.len()
        );
        for (i, named) in manager.archives.iter().enumerate() {
            log::info!(
                "  [{:2}] {} ({} entries)",
                i,
                named.name,
                named.archive.entry_count()
            );
        }

        Ok(manager)
    }

    /// Return the RA2 installation directory.
    pub fn ra2_dir(&self) -> &Path {
        &self.ra2_dir
    }

    /// `RawFile` on a relative path under the install directory, such as
    /// `taunts\tauam01.wav`: Windows opens it whatever the case of each
    /// component, so each one is matched exactly first, then without regard
    /// to ASCII case. Read from disk at each call; not part of the startup
    /// loose catalog, which holds top-level files only.
    pub fn read_install_file(&self, relative: &str) -> Option<Vec<u8>> {
        self.install_roots().find_map(|root| {
            let mut path = root.to_path_buf();
            for component in relative.split(['\\', '/']).filter(|part| !part.is_empty()) {
                let exact = path.join(component);
                path = if crate::util::file_system::exists(&exact) {
                    exact
                } else {
                    crate::util::case_insensitive_path::find(&path, component)?
                };
            }
            crate::util::file_system::read(&path).ok()
        })
    }

    /// Where a file of the installation is looked for: the mod folder first.
    pub(super) fn install_roots(&self) -> impl Iterator<Item = &Path> {
        self.mod_dir
            .as_deref()
            .into_iter()
            .chain(std::iter::once(self.ra2_dir.as_path()))
    }
}
