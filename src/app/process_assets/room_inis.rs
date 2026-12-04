use super::ProcessAssets;
use crate::rules::{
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
    original_flags: [bool; 5],
}

impl ProcessAssets {
    pub(crate) fn host_ini_pack(&self, mode: &str, computers: bool) -> Result<Arc<RoomIniPack>> {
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

    pub(crate) fn room_inis_active(&self, manifest: &RoomIniManifest, mode: &str) -> bool {
        self.active_room_inis
            .as_ref()
            .is_some_and(|active| active.manifest == *manifest && active.mode == mode)
    }

    #[cfg(test)]
    pub(crate) fn install_room_inis(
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
        result
    }

    pub(crate) fn restore_replay_inis(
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
        let original = self.native_rules.replace(owner).expect("checked above");
        let flags = [
            self.startup_kratos,
            self.startup_phobos,
            self.startup_npatch,
            self.startup_npatch_fixes,
            self.rules_keep_ares_off,
        ];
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
                original_flags: flags,
                other_mod_files: Default::default(),
            });
        }
        self.room_countries_changed = true;
        self.startup_kratos = rules.as_ref().is_some_and(|r| r.kratos());
        self.startup_phobos = rules.as_ref().is_some_and(|r| r.phobos());
        self.startup_npatch = rules.as_ref().is_some_and(|r| r.npatch());
        self.startup_npatch_fixes = rules.as_ref().is_some_and(|r| r.npatch_fixes());
        self.rules_keep_ares_off = rules.as_ref().is_some_and(|r| r.ares_kept_off());
        Ok(())
    }

    pub(crate) fn sync_room_inis(
        &mut self,
        session: &crate::app::match_runtime::session::MatchSession,
    ) -> Result<bool> {
        let Some(manifest) = session.room_inis() else {
            self.clear_room_inis();
            return Ok(true);
        };
        let mode = &session
            .network_setup()
            .ok_or_else(|| anyhow!("no room setup"))?
            .mode
            .override_file;
        let Some(pack) = session.verified_room_inis() else {
            self.clear_room_inis();
            return Ok(false);
        };
        if !self.room_inis_active(manifest, mode) {
            self.install_verified_room_inis(
                manifest,
                &pack.bytes,
                mode,
                session.official_ruleset().is_some(),
            )?;
        }
        Ok(true)
    }

    pub(crate) fn local_room_pack(
        &self,
        session: &crate::app::match_runtime::session::MatchSession,
    ) -> Result<Arc<RoomIniPack>> {
        let mode = &session
            .network_setup()
            .ok_or_else(|| anyhow!("no room setup"))?
            .mode
            .override_file;
        ensure!(
            mode.is_empty()
                || self
                    .shareable_modes
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(mode)),
            "the selected game mode is unavailable in this installation"
        );
        self.host_ini_pack(mode, session.network_seats_computers())
    }

    pub(crate) fn refresh_room_countries(
        &mut self,
        in_room: bool,
        shell: &mut crate::app::shell_rules::ShellRules,
        frontend: &mut crate::app::frontend::state::FrontendState,
    ) {
        if !in_room && self.manager.is_some() {
            self.clear_room_inis();
        }
        if std::mem::take(&mut self.room_countries_changed) {
            self.refresh_multiplayer_country_bodies();
            shell.project_network_countries(self);
            if let Some(rules) = shell.rules() {
                frontend.skirmish_shell_state.refresh_country_catalog(rules);
            }
            frontend
                .multiplayer_shell_runtime
                .refresh_multiplayer_country_catalog(self);
        }
    }

    pub(crate) fn clear_room_inis(&mut self) {
        if let Some(active) = self.active_room_inis.take() {
            self.room_countries_changed = true;
            if let Some(manager) = &mut self.manager {
                manager.room_inis = None;
            }
            self.native_rules = Some(active.original);
            [
                self.startup_kratos,
                self.startup_phobos,
                self.startup_npatch,
                self.startup_npatch_fixes,
                self.rules_keep_ares_off,
            ] = active.original_flags;
        }
    }
}
