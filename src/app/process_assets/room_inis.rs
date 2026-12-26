use super::{ProcessAssets, StartupRuleSettings};
use crate::rules::{
    ini_parser::IniFile,
    process_owner::NativeRulesProcessOwner,
    retail_sources::RetailRulesSources,
    room_inis::{BoundRoomInis, RoomIniManifest, RoomIniPack},
};
use anyhow::{Result, anyhow, ensure};
use std::sync::Arc;

pub(super) struct ActiveRoomInis {
    manifest: RoomIniManifest,
    mode: String,
    pub(super) bound: Arc<BoundRoomInis>,
    pub(super) other_mod_files: std::sync::OnceLock<Option<[u8; 32]>>,
    original: NativeRulesProcessOwner,
    original_settings: StartupRuleSettings,
}

/// Gameplay inputs advertised or already verified for the current network room.
pub struct RoomIniInputs<'a> {
    pub mode: Option<&'a str>,
    pub manifest: Option<&'a RoomIniManifest>,
    pub official: Option<&'a crate::rules::room_inis::OfficialRuleset>,
    pub verified: Option<&'a RoomIniPack>,
    pub computers: bool,
}

impl ProcessAssets {
    pub fn official_start_inputs_active(&self, inputs: RoomIniInputs<'_>) -> bool {
        let (Some(pin), Some(pack), Some(mode)) = (inputs.official, inputs.verified, inputs.mode)
        else {
            return false;
        };
        pin.source_sha256 == pack.manifest.source_sha256
            && self.room_inis_active(&pack.manifest, mode)
    }

    /// The installation reads the gameplay INI roots `pin` replaces.
    pub fn check_official_roots(
        &self,
        pin: &crate::rules::room_inis::OfficialRuleset,
    ) -> Result<&crate::assets::asset_manager::AssetManager> {
        let assets = self
            .manager()
            .ok_or_else(|| anyhow!("room assets are loading"))?;
        let expected_roots = assets.installed_ini_roots().with_official_gameplay_files();
        if !pin.matches_gameplay_roots(&expected_roots) {
            return Err(crate::rules::room_inis::GameplayIniRootsMismatch.into());
        }
        Ok(assets)
    }

    /// `pin`'s files from this installation, as the in-game lobby takes them
    /// before it downloads them: `None` unless every one is here unchanged.
    pub fn local_official_pack(
        &self,
        pin: &crate::rules::room_inis::OfficialRuleset,
        mode: &str,
    ) -> Result<Option<RoomIniPack>> {
        pin.local_pack(self.check_official_roots(pin)?, mode)
    }

    pub fn host_ini_pack(&self, mode: &str, computers: bool) -> Result<Arc<RoomIniPack>> {
        let mut cache = self
            .host_ini_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((cached_mode, cached_ai, pack)) = cache.as_ref()
            && cached_mode == mode
            && *cached_ai == computers
        {
            return Ok(pack.clone());
        }
        let assets = self
            .manager()
            .ok_or_else(|| anyhow!("room assets are loading"))?;
        let pack = Arc::new(RoomIniPack::capture(assets, mode, computers)?);
        *cache = Some((mode.to_owned(), computers, pack.clone()));
        Ok(pack)
    }

    pub fn room_inis_active(&self, manifest: &RoomIniManifest, mode: &str) -> bool {
        self.active_room_inis
            .as_ref()
            .is_some_and(|active| active.manifest == *manifest && active.mode == mode)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_room_inis(
        &mut self,
        manifest: &RoomIniManifest,
        bytes: &[u8],
        mode: &str,
    ) -> Result<()> {
        self.install_verified_room_inis(manifest, bytes, mode, false)
    }

    fn install_verified_room_inis(
        &mut self,
        manifest: &RoomIniManifest,
        bytes: &[u8],
        mode: &str,
        official: bool,
    ) -> Result<()> {
        if self.room_inis_active(manifest, mode) {
            return manifest.verify(bytes);
        }
        let mut assets = self
            .manager
            .take()
            .ok_or_else(|| anyhow!("room assets are loading"))?;
        let result = BoundRoomInis::bind_for_room(&assets, manifest, bytes, mode, official)
            .and_then(|bound| self.activate_room_inis(&mut assets, manifest, mode, bound));
        self.manager = Some(assets);
        result?;
        // A new room rules owner did not go through the multiplayer menu's
        // country allocation. Use only its declared countries, without a personal Side.
        self.read_multiplayer_country(&IniFile::empty(), -1);
        Ok(())
    }

    pub fn restore_replay_inis(
        &mut self,
        assets: &mut crate::assets::asset_manager::AssetManager,
        recorded: &crate::rules::room_inis::RecordedRoomRules,
    ) -> Result<()> {
        let bound = recorded.bind(assets)?;
        self.activate_room_inis(assets, &recorded.manifest, &recorded.mode, bound)
    }

    fn activate_room_inis(
        &mut self,
        assets: &mut crate::assets::asset_manager::AssetManager,
        manifest: &RoomIniManifest,
        mode: &str,
        bound: BoundRoomInis,
    ) -> Result<()> {
        ensure!(self.native_rules.is_some(), "room rules are not loaded");
        let bound = Arc::new(bound);
        let audio = self
            .audio_catalog
            .as_ref()
            .ok_or_else(|| anyhow!("room audio definitions are unavailable"))?;
        let previous = assets.room_inis.replace(bound.clone());
        let candidate = RetailRulesSources::select(assets).and_then(|sources| {
            sources
                .with_personal_rules(self.personal_rules.clone())
                .into_startup(
                    audio.definitions.sounds().clone(),
                    audio.definitions.eva().clone(),
                )
        });
        let startup = match candidate {
            Ok(startup) => startup,
            Err(error) => {
                assets.room_inis = previous;
                anyhow::bail!("the room's gameplay INIs could not load: {error}");
            }
        };
        let (rules, _, owner) = startup.into_parts();
        let startup_rules = StartupRuleSettings::from_rules(rules.as_ref(), owner.fixed_art());
        let original = self.native_rules.replace(owner).expect("checked above");
        if let Some(active) = &mut self.active_room_inis {
            active.manifest = manifest.clone();
            active.mode = mode.to_owned();
            active.bound = bound;
            active.other_mod_files.take();
        } else {
            self.active_room_inis = Some(ActiveRoomInis {
                manifest: manifest.clone(),
                mode: mode.to_owned(),
                bound,
                original,
                original_settings: self.startup_rules,
                other_mod_files: Default::default(),
            });
        }
        self.room_countries_changed = true;
        self.startup_rules = startup_rules;
        Ok(())
    }

    pub fn sync_room_inis(&mut self, inputs: RoomIniInputs<'_>) -> Result<bool> {
        let Some(manifest) = inputs.manifest else {
            self.clear_room_inis();
            return Ok(true);
        };
        let mode = inputs.mode.ok_or_else(|| anyhow!("no room setup"))?;
        let Some(pack) = inputs.verified else {
            self.clear_room_inis();
            return Ok(false);
        };
        if !self.room_inis_active(manifest, mode) {
            self.install_verified_room_inis(
                manifest,
                &pack.bytes,
                mode,
                inputs.official.is_some(),
            )?;
        }
        Ok(true)
    }

    pub fn local_room_pack(&self, inputs: RoomIniInputs<'_>) -> Result<Arc<RoomIniPack>> {
        let mode = inputs.mode.ok_or_else(|| anyhow!("no room setup"))?;
        ensure!(
            mode.is_empty()
                || self
                    .shareable_modes
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(mode)),
            "the selected game mode is unavailable in this installation"
        );
        self.host_ini_pack(mode, inputs.computers)
    }

    pub fn refresh_room_countries(
        &mut self,
        in_room: bool,
        shell: &mut crate::app::shell_rules::ShellRules,
        skirmish: &mut crate::ui::skirmish_shell::SkirmishShellState,
        multiplayer: &mut crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    ) {
        if !in_room && self.manager.is_some() {
            self.clear_room_inis();
        }
        if std::mem::take(&mut self.room_countries_changed) {
            self.refresh_multiplayer_country_bodies();
            shell.project_network_countries(self);
            if let Some(rules) = shell.rules() {
                skirmish.refresh_country_catalog(rules);
            }
            multiplayer.refresh_multiplayer_country_catalog(self);
        }
    }

    pub fn clear_room_inis(&mut self) {
        if let Some(active) = self.active_room_inis.take() {
            self.room_countries_changed = true;
            if let Some(manager) = &mut self.manager {
                manager.room_inis = None;
            }
            self.native_rules = Some(active.original);
            self.startup_rules = active.original_settings;
            self.use_own_phobos_setting();
        }
    }
}
