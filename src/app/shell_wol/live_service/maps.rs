//! Bounded, cancellable downloads of official rules and transfers of maps, seeds and previews.
//! Existing source, staging, generation and UI owners decide what those bytes mean.
use super::{LiveService, http};
use crate::app::PlatformState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::maps::{self as shared_maps, GeneratedMapManifest};
use crate::app::shell_network_setup::{accept_network_map_source, set_network_map_progress};
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::map::source::{LoadedTransferAsset, TransferResource};
use crate::ui::shell::controller::DialogController;
use crate::util::time::{Duration, Instant};
use anyhow::{Result, anyhow, ensure};
use std::path::PathBuf;
use std::sync::Arc;
/// The lobby's map transfer chunk (docs/en/lobby-protocol.md, `map_upload`):
/// each chunk but a transfer's last holds exactly this many bytes, which
/// [`Transfer::append_chunk`] alone checks.
const MAP_CHUNK_BYTES: usize = 32768;
const MAP_PROGRESS_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(PartialEq, Eq)]
struct Key {
    host: bool,
    rules: Option<crate::rules::room_inis::RoomIniManifest>,
    room: String,
    digest: String,
    total: usize,
    effective_digest: String,
    random: Option<GeneratedMapManifest>,
}
impl Key {
    // Authored campaign maps are checked by the campaign loader. They need only
    // the official rules transfer, so their map has no transfer length here.
    fn selection(session: &MatchSession) -> Result<Option<(&str, usize, &str)>> {
        if let Some(campaign) = session.campaign_room() {
            let (digest, effective) = campaign.online_agreement();
            return Ok(Some((digest, 0, effective)));
        }
        let Some(map) = session.network_map_metadata() else {
            return Ok(None);
        };
        Ok(Some((
            &map.source_sha256,
            shared_maps::transfer_length(map)?,
            &map.effective_digest,
        )))
    }

    fn asset(&self, resource: TransferResource) -> (&str, usize) {
        if resource == TransferResource::Rules {
            let rules = self.rules.as_ref().expect("selected rules manifest");
            (&rules.source_sha256, rules.byte_length)
        } else if resource == TransferResource::Preview {
            let preview = &self.random.as_ref().expect("random preview").preview;
            (&preview.source_sha256, preview.byte_length)
        } else {
            (&self.digest, self.total)
        }
    }
}
#[derive(Clone, Copy)]
enum Direction {
    Upload,
    Download,
}
struct Transfer {
    /// Dropping the selection cancels map work still waiting for its turn.
    active: Arc<()>,
    resource: TransferResource,
    direction: Direction,
    bytes: Vec<u8>,
    offset: usize,
    in_flight: bool,
    retry_at: Instant,
    deadline: Instant,
    retries: u8,
    directory: PathBuf,
}
impl LiveService {
    fn request_official_pack(
        &self,
        generation: u64,
        active: &Arc<()>,
        session: &MatchSession,
        config: &crate::app::config::Config,
        downloaded: Option<Vec<u8>>,
    ) -> Result<()> {
        let pin = session
            .official_ruleset()
            .ok_or_else(|| anyhow!("the lobby has no official ruleset"))?;
        let setup = session
            .network_setup()
            .ok_or_else(|| anyhow!("no room setup"))?;
        self.request_map(
            generation,
            active,
            http::MapIo::OfficialRulesPack {
                pin: Box::new(pin.clone()),
                mode: setup.mode.override_file.clone(),
                directory: config
                    .game_config()
                    .map(|game| game.paths.settings_dir().join("OfficialRules")),
                downloaded,
            },
        )
    }

    fn request_map(&self, transfer: u64, active: &Arc<()>, io: http::MapIo) -> Result<()> {
        self.requests.send(http::Request::Map {
            transfer,
            active: Arc::downgrade(active),
            io,
            completed: self.requests.clone(),
        })?;
        Ok(())
    }
}
impl Transfer {
    fn append_chunk(
        &mut self,
        key: &Key,
        digest: &str,
        total: usize,
        offset: usize,
        bytes: &[u8],
        complete: bool,
    ) -> Result<()> {
        let (expected_digest, expected_total) = key.asset(self.resource);
        let expected_size = MAP_CHUNK_BYTES.min(expected_total.saturating_sub(self.offset));
        ensure!(
            digest == expected_digest
                && total == expected_total
                && offset == self.offset
                && bytes.len() == expected_size
                && !bytes.is_empty()
                && complete == (offset + bytes.len() == total),
            "invalid map chunk"
        );
        self.bytes.extend_from_slice(bytes);
        self.advanced_to(self.offset + bytes.len());
        Ok(())
    }
}
enum FailureNotice<'a> {
    Retry(&'a str),
    Notice(&'static str),
}

#[derive(Default)]
pub(super) struct Transfers {
    syncing_rules: bool,
    active: bool,
    generation: u64,
    key: Option<Key>,
    transfer: Option<Transfer>,
    next_resource: Option<TransferResource>,
    complete: bool,
    failed: bool,
    generated: Option<GeneratedMapManifest>,
    /// The room and map of the lobby's latest `map_available`. The lobby's
    /// map library sends it with the host's settings when it already holds
    /// the map, before the host's upload has begun.
    available: Option<(String, String, usize)>,
    /// VERA: a guest's download of a map it does not have waits for the
    /// player's answer to the room's missing-map offer.
    asking: bool,
    /// VERA: the match whose map a watcher's game downloads, which takes
    /// the room's place (docs/en/lobby-protocol.md "Watching").
    watching: Option<String>,
}

pub(super) fn received_options(
    frontend: &mut FrontendState,
    session: &mut MatchSession,
    service: &mut LiveService,
    generated: Option<GeneratedMapManifest>,
) -> Result<()> {
    shared_maps::accept_generated_manifest(
        &mut frontend.multiplayer_shell_runtime,
        session,
        service.maps.generated.as_ref(),
        generated.as_ref(),
    )?;
    service.maps.generated = generated;
    service.maps.active = true;
    Ok(())
}

/// A watcher's game fetches the map of the match `match_id`, as a guest
/// fetches its room's: from its own maps, its cache, then the lobby.
pub(super) fn watch(service: &mut LiveService, match_id: String) {
    service.maps.watching = Some(match_id);
    service.maps.generated = None;
    service.maps.active = true;
}

pub(super) fn cancel(
    frontend: &mut FrontendState,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    service: &mut LiveService,
) {
    service.maps.syncing_rules = false;
    service.maps.active = false;
    service.maps.watching = None;
    service.maps.generation = service.maps.generation.wrapping_add(1);
    service.maps.key = None;
    service.maps.transfer = None;
    service.maps.generated = None;
    service.maps.next_resource = None;
    service.maps.available = None;
    service.maps.failed = false;
    service.maps.complete = false;
    service.maps.asking = false;
    crate::app::shell_network_setup::close_missing_map_offer(
        window,
        &mut frontend.multiplayer_setup,
    );
    set_network_map_progress(&mut frontend.network_setup_protocol, session, None);
}
pub(super) fn poll(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    platform: &PlatformState,
    config: &crate::app::config::Config,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
) {
    let mut transfers = std::mem::take(&mut service.maps);
    if let Err(error) = transfers.poll(
        frontend,
        dialogs,
        shell_layout,
        maps,
        platform,
        config,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        renderer,
        service,
    ) {
        log::warn!("Online room file transfer failed: {error:#}");
        transfers.fail(
            frontend,
            dialogs,
            shell_layout,
            maps,
            &platform.window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    service.maps = transfers;
}
impl Transfers {
    pub(super) fn select_official_ruleset(
        &mut self,
        session: &mut MatchSession,
        pin: crate::rules::room_inis::OfficialRuleset,
    ) -> Result<()> {
        let changed = session.official_ruleset() != Some(&pin);
        session.select_official_ruleset(pin)?;
        if changed {
            // Even a return to the same map between polls must verify the newly selected rules.
            self.key = None;
            self.transfer = None;
        }
        Ok(())
    }

    pub(super) fn current_verified(&self, session: &MatchSession, wol: Option<&WolVisit>) -> bool {
        self.complete && self.matches_selection(session, wol)
    }

    fn matches_selection(&self, session: &MatchSession, wol: Option<&WolVisit>) -> bool {
        let Ok(Some((digest, total, effective))) = Key::selection(session) else {
            return false;
        };
        self.key.as_ref().is_some_and(|key| {
            key.digest == digest
                && key.total == total
                && key.effective_digest == effective
                && key.host == (session.host() && self.watching.is_none())
                && key.rules.as_ref() == session.room_inis()
                && key.random == self.generated
                && self.scope(wol).is_some_and(|scope| scope == key.room)
        })
    }
    /// The current attempt failed and cannot advance.
    pub(super) fn failed(&self) -> bool {
        self.failed
    }
    /// What the transfer belongs to: the room this game is in, or the match
    /// it watches.
    fn scope(&self, wol: Option<&WolVisit>) -> Option<String> {
        self.watching.clone().or_else(|| {
            super::super::lobby::current_channel(wol).map(|channel| channel.name.clone())
        })
    }
    fn fail(
        &mut self,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        window: &crate::app::state::PlatformWindow,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
    ) {
        let can_retry = !match_state.session.host()
            && frontend
                .network_setup_protocol
                .as_ref()
                .is_none_or(|setup| setup.offers_map_retry())
            && self.matches_selection(&match_state.session, frontend.wol.as_ref());
        let map = match_state
            .session
            .network_map_metadata()
            .filter(|_| can_retry)
            .map(|map| map.display_name.as_str());
        match self.stop_failed(map) {
            Some(FailureNotice::Retry(name)) => {
                let name = name.to_owned();
                let message = crate::i18n::tr_fill("VERA:RoomMapRetryPrompt", &[("map", &name)]);
                crate::app::shell_network_setup::offer_missing_map(
                    window,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    name,
                    message,
                    "VERA:RoomMapRetry",
                );
            }
            Some(FailureNotice::Notice(key)) => {
                crate::app::shell_network_setup::close_missing_map_offer(
                    window,
                    &mut frontend.multiplayer_setup,
                );
                super::notice(
                    frontend,
                    dialogs,
                    shell_layout,
                    maps,
                    window,
                    match_state,
                    rules,
                    process_assets,
                    strings,
                    renderer,
                    &crate::i18n::tr(key),
                );
            }
            None => {}
        }
        set_network_map_progress(
            &mut frontend.network_setup_protocol,
            &match_state.session,
            None,
        );
    }

    fn stop_failed<'a>(&mut self, retry_map: Option<&'a str>) -> Option<FailureNotice<'a>> {
        if self.failed {
            return None;
        }
        let notice = match retry_map {
            _ if self.syncing_rules => FailureNotice::Notice("VERA:OfficialInisUnavailable"),
            // The guest's source lookup and final verification can fail on either
            // side of the chunk phase, when no transfer buffer exists.
            Some(name) => FailureNotice::Retry(name),
            _ if self
                .transfer
                .as_ref()
                .is_some_and(|t| t.retries > 0 || Instant::now() > t.deadline) =>
            {
                FailureNotice::Notice("VERA:MapTransferInterrupted")
            }
            _ => FailureNotice::Notice("VERA:MapTransferFailed"),
        };
        self.failed = true;
        self.complete = false;
        self.transfer = None;
        self.next_resource = None;
        self.asking = false;
        Some(notice)
    }

    fn poll(
        &mut self,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        service: &mut LiveService,
    ) -> Result<()> {
        if !self.active {
            return Ok(());
        }
        if match_state.session.network_setup().is_none()
            || match_state.session.official_ruleset().is_none()
        {
            self.key = None;
            self.transfer = None;
            self.next_resource = None;
            self.complete = false;
            set_network_map_progress(
                &mut frontend.network_setup_protocol,
                &match_state.session,
                None,
            );
            return Ok(());
        }
        let Some((digest, total, effective)) = Key::selection(&match_state.session)? else {
            return Ok(());
        };
        let Some(scope) = self.scope(frontend.wol.as_ref()) else {
            return Ok(());
        };
        let seed = shared_maps::generated_selection(&match_state.session);
        if seed && self.generated.is_none() {
            return Ok(());
        }
        let key = Key {
            host: match_state.session.host() && self.watching.is_none(),
            rules: match_state.session.room_inis().cloned(),
            room: scope,
            digest: digest.to_owned(),
            total,
            effective_digest: effective.to_owned(),
            random: self.generated.clone(),
        };
        if self.select_map(
            key,
            crate::app::shell_network_setup::missing_map_download_agreed(
                frontend.multiplayer_setup.as_ref(),
            ),
        ) {
            crate::app::shell_network_setup::close_missing_map_offer(
                &platform.window,
                &mut frontend.multiplayer_setup,
            );
        }
        let campaign = match_state.session.campaign_room().is_some();
        if !campaign {
            self.recheck_lost_source(&match_state.session, seed);
        }
        if self.failed || self.complete {
            return Ok(());
        }
        if match_state.session.verified_room_inis().is_some() {
            process_assets.sync_room_inis(match_state.session.room_ini_inputs())?;
            if campaign {
                self.complete = true;
                self.transfer = None;
                self.next_resource = None;
                self.syncing_rules = false;
                if let Some(protocol) = &mut frontend.network_setup_protocol {
                    let verified =
                        crate::app::shell_network_setup::campaign_room::local_map_verified(
                            &match_state.session,
                        ) == Some(true);
                    protocol.finish_campaign_rules(verified, self.watching.is_some());
                }
                return Ok(());
            }
            if self.next_resource != Some(TransferResource::Rules)
                && self
                    .transfer
                    .as_ref()
                    .is_none_or(|t| t.resource != TransferResource::Rules)
            {
                self.syncing_rules = false;
            }
        }
        if let Some(resource) = self.next_resource.take() {
            self.begin_resource(
                frontend,
                dialogs,
                shell_layout,
                maps,
                platform,
                config,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                renderer,
                service,
                resource,
            )?;
        }
        if self.asking {
            if !crate::app::shell_network_setup::missing_map_download_agreed(
                frontend.multiplayer_setup.as_ref(),
            ) {
                return Ok(());
            }
            self.agreed_to_download();
            set_network_map_progress(
                &mut frontend.network_setup_protocol,
                &match_state.session,
                Some((0, total as u32)),
            );
        }
        let Some(transfer) = self.transfer.as_mut() else {
            return Ok(());
        };
        ensure!(
            Instant::now() <= transfer.deadline,
            "map transfer timed out"
        );
        if transfer.in_flight || Instant::now() < transfer.retry_at {
            return Ok(());
        }
        let key = self.key.as_ref().expect("transfer key");
        let (digest, total) = key.asset(transfer.resource);
        let request = match transfer.direction {
            Direction::Upload => {
                let end = (transfer.offset + MAP_CHUNK_BYTES).min(total);
                let id = service.next_request;
                service.next_request = service.next_request.wrapping_add(1);
                http::MapIo::UploadMapChunk {
                    resource: transfer.resource,
                    id,
                    digest: digest.to_owned(),
                    total,
                    offset: transfer.offset,
                    bytes: transfer.bytes[transfer.offset..end].to_vec(),
                }
            }
            Direction::Download if transfer.resource == TransferResource::Rules => {
                let pin = match_state
                    .session
                    .official_ruleset()
                    .ok_or_else(|| anyhow!("no official ruleset"))?;
                http::MapIo::OfficialRulesChunk {
                    version: pin.version.clone(),
                    digest: digest.to_owned(),
                    offset: transfer.offset,
                }
            }
            Direction::Download => http::MapIo::MapChunk {
                resource: transfer.resource,
                seed_digest: key.digest.clone(),
                digest: digest.to_owned(),
                offset: transfer.offset,
                match_id: self.watching.clone(),
            },
        };
        service.request_map(self.generation, &transfer.active, request)?;
        transfer.in_flight = true;
        Ok(())
    }
    /// A changed selection dismisses any prompt for the previous map.
    fn select_map(&mut self, key: Key, retry: bool) -> bool {
        let changed = self.key.as_ref() != Some(&key);
        if changed || self.failed && retry {
            self.forget_other_available(&key);
            self.asking = false;
            self.generation = self.generation.wrapping_add(1);
            self.transfer = None;
            self.complete = false;
            self.failed = false;
            self.syncing_rules = key.rules.is_some();
            self.next_resource = Some(if key.rules.is_some() {
                TransferResource::Rules
            } else if key.random.is_some() {
                TransferResource::Seed
            } else {
                TransferResource::Map
            });
            self.key = Some(key);
        }
        changed
    }
    fn try_local_official_rules(
        &self,
        session: &mut MatchSession,
        process_assets: &ProcessAssets,
    ) -> Result<bool> {
        let pin = session
            .official_ruleset()
            .ok_or_else(|| anyhow!("the lobby has no official ruleset"))?;
        let mode = &session
            .network_setup()
            .ok_or_else(|| anyhow!("no setup"))?
            .mode
            .override_file;
        let assets = process_assets
            .manager()
            .ok_or_else(|| anyhow!("room assets are loading"))?;
        let expected_roots = assets.installed_ini_roots().with_official_gameplay_files();
        ensure!(
            pin.matches_gameplay_roots(&expected_roots),
            "room rules require different gameplay INI roots"
        );
        if session.verified_room_inis().is_none()
            && let Some(local) = pin.local_pack(assets, mode)?
        {
            session.accept_room_inis(Arc::new(local))?;
        }
        Ok(session.verified_room_inis().is_some())
    }

    fn begin_resource(
        &mut self,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        service: &mut LiveService,
        resource: TransferResource,
    ) -> Result<()> {
        let key = self.key.as_ref().expect("transfer key");
        let (digest, total) = key.asset(resource);
        if resource == TransferResource::Rules {
            if self.try_local_official_rules(&mut match_state.session, process_assets)? {
                self.next_resource = Some(if key.random.is_some() {
                    TransferResource::Seed
                } else {
                    TransferResource::Map
                });
                return Ok(());
            }
            let active = Arc::new(());
            service.request_official_pack(
                self.generation,
                &active,
                &match_state.session,
                config,
                None,
            )?;
            let now = Instant::now();
            self.transfer = Some(Transfer {
                active,
                resource,
                direction: Direction::Download,
                bytes: Vec::new(),
                offset: 0,
                in_flight: true,
                retry_at: now,
                deadline: now + MAP_PROGRESS_TIMEOUT,
                retries: 0,
                directory: PathBuf::new(),
            });
            return Ok(());
        }
        let game_config = config
            .game_config()
            .ok_or_else(|| anyhow!("no asset directory"))?;
        let directory = game_config.paths.settings_dir().join("NetworkMaps");
        let host = key.host;
        let local = if resource == TransferResource::Map
            && host
            && match_state.session.official_ruleset().is_some()
        {
            let session = &mut match_state.session;
            let file = session
                .network_setup()
                .and_then(|setup| setup.selected_map_file.as_deref())
                .ok_or_else(|| anyhow!("no selected online map"))?;
            let metadata = session
                .network_map_metadata()
                .ok_or_else(|| anyhow!("no selected map metadata"))?;
            let assets = process_assets
                .manager()
                .ok_or_else(|| anyhow!("assets missing"))?;
            let ares = process_assets.reads_ares_way();
            let loaded = maps.catalog().recheck_host_map(
                file,
                metadata,
                &game_config.paths.ra2_dir,
                assets,
                ares,
                session.network_local_map_source(),
            );
            if let Some(loaded) = loaded {
                let effective =
                    crate::map::source::effective_network_map_digest(&loaded.ini, false, ares);
                if shared_maps::republish_changed_map(
                    effective.clone(),
                    session,
                    &mut frontend.network_setup_protocol,
                )? {
                    session.accept_external_network_map_source(loaded.source, effective)?;
                    self.active = false;
                    return Ok(());
                }
                shared_maps::install_authored_preview(
                    &mut frontend.network_setup_protocol,
                    &loaded,
                )?;
                Some(loaded.source)
            } else {
                None
            }
        } else {
            shared_maps::local_transfer_source(
                config.game_config(),
                frontend,
                maps,
                &match_state.session,
                process_assets,
                resource,
            )?
        };
        let assets = process_assets
            .manager()
            .ok_or_else(|| anyhow!("assets missing"))?;
        let metadata = match_state
            .session
            .network_map_metadata()
            .expect("transfer metadata");
        if let Some(source) = &local {
            ensure!(
                source.physical_identity() == Some((total, digest)),
                "local resource changed"
            );
        }
        let upload = if host {
            Some(crate::map::source::prepare_transfer_map_source(
                local
                    .as_ref()
                    .ok_or_else(|| anyhow!("host resource missing"))?,
                assets,
            )?)
        } else {
            None
        };
        if resource != TransferResource::Preview
            && let Some(source) = local.clone()
        {
            let effective = metadata.effective_digest.clone();
            match_state
                .session
                .accept_verified_network_map_source(source, effective)?;
            if !host || self.lobby_holds(resource) {
                return self.finish_resource(
                    frontend,
                    dialogs,
                    shell_layout,
                    maps,
                    &platform.window,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    renderer,
                    resource,
                );
            }
        }
        let now = Instant::now();
        let active = Arc::new(());
        self.transfer = Some(Transfer {
            active: Arc::clone(&active),
            resource,
            direction: if host {
                Direction::Upload
            } else {
                Direction::Download
            },
            bytes: Vec::new(),
            offset: 0,
            in_flight: true,
            retry_at: now,
            deadline: now + MAP_PROGRESS_TIMEOUT,
            retries: 0,
            directory: directory.clone(),
        });
        set_network_map_progress(
            &mut frontend.network_setup_protocol,
            &match_state.session,
            Some((0, total as u32)),
        );
        let io = if let Some(source) = upload {
            http::MapIo::ReadMapUpload {
                source,
                digest: digest.to_owned(),
                total,
            }
        } else {
            http::MapIo::CachedMap {
                resource,
                directory,
                digest: digest.to_owned(),
                total,
            }
        };
        service.request_map(self.generation, &active, io)?;
        Ok(())
    }
    /// A finished transfer stands only while the session holds the map it
    /// verified. A match's end drops that map
    /// (`MatchSession::return_to_network_lobby`), but a room reopened for a
    /// rematch keeps its map and so this key. Without a fresh check, a game
    /// whose match end lands after the reopen, host or guest, keeps reporting
    /// map status 0, and the host's Start waits on it until it times out. The
    /// lobby still holds the room's map, so nothing is uploaded again
    /// (`lobby_holds`).
    fn recheck_lost_source(
        &mut self,
        session: &crate::app::match_runtime::session::MatchSession,
        seed: bool,
    ) {
        if self.complete && session.network_local_map_source().is_none() {
            self.complete = false;
            self.next_resource = Some(if seed {
                TransferResource::Seed
            } else {
                TransferResource::Map
            });
        }
    }
    /// Whether the lobby already has this room's map, so the host need not
    /// upload it. Generated maps and their previews always come from the host.
    fn lobby_holds(&self, resource: TransferResource) -> bool {
        resource == TransferResource::Map
            && self.key.as_ref().zip(self.available.as_ref()).is_some_and(
                |(key, (room, digest, total))| {
                    key.random.is_none()
                        && &key.room == room
                        && &key.digest == digest
                        && key.total == *total
                },
            )
    }
    /// A `map_available` for an earlier map says nothing about `key`'s: after
    /// L, another map, then L again, the lobby may not copy L this time, and
    /// its guests would wait for an upload. One for `key` that came first stays.
    fn forget_other_available(&mut self, key: &Key) {
        if self
            .available
            .as_ref()
            .is_some_and(|(room, digest, total)| {
                (room, digest, *total) != (&key.room, &key.digest, key.total)
            })
        {
            self.available = None;
        }
    }
    /// A `map_available` for the host's own upload ends it: the lobby has
    /// the map, so the rest need not be sent.
    fn heard_available(
        &mut self,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        window: &crate::app::state::PlatformWindow,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        room: Option<String>,
        digest: &str,
        total: usize,
    ) -> Result<()> {
        self.available = room.map(|room| (room, digest.to_owned(), total));
        let uploading = self
            .transfer
            .as_ref()
            .filter(|transfer| matches!(transfer.direction, Direction::Upload))
            .map(|transfer| transfer.resource);
        match uploading {
            Some(resource) if self.lobby_holds(resource) => {
                set_network_map_progress(
                    &mut frontend.network_setup_protocol,
                    &match_state.session,
                    Some((total as u32, total as u32)),
                );
                self.finish_resource(
                    frontend,
                    dialogs,
                    shell_layout,
                    maps,
                    window,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    renderer,
                    resource,
                )
            }
            _ => Ok(()),
        }
    }
    fn finish_resource(
        &mut self,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        window: &crate::app::state::PlatformWindow,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        resource: TransferResource,
    ) -> Result<()> {
        self.transfer = None;
        if resource == TransferResource::Rules {
            let key = self.key.as_ref().expect("room files");
            self.next_resource = Some(if key.random.is_some() {
                TransferResource::Seed
            } else {
                TransferResource::Map
            });
            return Ok(());
        }
        if resource != TransferResource::Preview
            && self.key.as_ref().is_some_and(|key| key.random.is_some())
        {
            self.next_resource = Some(TransferResource::Preview);
            return Ok(());
        }
        let source = match_state
            .session
            .network_local_map_source()
            .cloned()
            .ok_or_else(|| anyhow!("verified source missing"))?;
        let effective = match_state
            .session
            .network_local_map_effective_digest()
            .ok_or_else(|| anyhow!("effective map missing"))?
            .to_owned();
        accept_network_map_source(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            source,
            effective,
        )?;
        self.complete = true;
        // The map arrived: the offer showing its download closes.
        crate::app::shell_network_setup::close_missing_map_offer(
            window,
            &mut frontend.multiplayer_setup,
        );
        Ok(())
    }
    fn accept_download(
        &mut self,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &mut Maps,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        loaded: LoadedTransferAsset,
        resource: TransferResource,
    ) -> Result<()> {
        shared_maps::accept_transfer_asset(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            &mut match_state.session,
            process_assets,
            loaded,
            resource,
            self.generated.as_ref(),
        )?;
        self.finish_resource(
            frontend,
            dialogs,
            shell_layout,
            maps,
            &platform.window,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            renderer,
            resource,
        )
    }
    /// A previous attempt can finish its cache lookup or install after a new
    /// attempt has already started on this connection.
    fn transfer_for_response(&self, generation: u64) -> Option<&Transfer> {
        self.transfer
            .as_ref()
            .filter(|_| generation == self.generation)
    }
    fn response(
        &mut self,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &mut Maps,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        renderer: &RendererState,
        service: &mut LiveService,
        response: http::Response,
    ) -> Result<()> {
        let generation = match &response {
            http::Response::MapChunk { transfer, .. }
            | http::Response::OfficialRulesPack { transfer, .. }
            | http::Response::MapUploadPrepared { transfer, .. }
            | http::Response::MapUploaded { transfer, .. }
            | http::Response::CachedMap { transfer, .. }
            | http::Response::MapInstalled { transfer, .. }
            | http::Response::MapPending { transfer }
            | http::Response::MapFailure { transfer, .. } => *transfer,
            _ => return Ok(()),
        };
        let Some(resource) = self.transfer_for_response(generation).map(|t| t.resource) else {
            return Ok(());
        };
        if !self.matches_selection(&match_state.session, frontend.wol.as_ref()) {
            return Ok(());
        }
        let key = self.key.as_ref().expect("current transfer key");
        let (digest, total) = key.asset(resource);
        match response {
            http::Response::OfficialRulesPack {
                pin, mode, pack, ..
            } => {
                let session = &mut match_state.session;
                if session.official_ruleset() != Some(pin.as_ref())
                    || session
                        .network_setup()
                        .is_none_or(|setup| !setup.mode.override_file.eq_ignore_ascii_case(&mode))
                {
                    self.transfer = None;
                    self.next_resource = Some(TransferResource::Rules);
                } else if let Some(pack) = pack? {
                    session.accept_room_inis(Arc::new(pack))?;
                    self.finish_resource(
                        frontend,
                        dialogs,
                        shell_layout,
                        maps,
                        &platform.window,
                        match_state,
                        rules_source,
                        shell_rules,
                        process_assets,
                        strings,
                        renderer,
                        resource,
                    )?;
                } else {
                    self.transfer.as_mut().unwrap().in_flight = false;
                    set_network_map_progress(
                        &mut frontend.network_setup_protocol,
                        session,
                        Some((0, total as u32)),
                    );
                }
            }
            http::Response::MapUploadPrepared { bytes, .. } => {
                ensure!(bytes.len() == total, "prepared resource differs");
                let transfer = self.transfer.as_mut().unwrap();
                transfer.bytes = bytes;
                transfer.in_flight = false;
            }
            http::Response::CachedMap {
                loaded: Some(loaded),
                ..
            }
            | http::Response::MapInstalled { loaded, .. } => self.accept_download(
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                maps,
                platform,
                config,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                renderer,
                loaded,
                resource,
            )?,
            http::Response::CachedMap { loaded: None, .. } => {
                self.transfer.as_mut().unwrap().in_flight = false;
                // Quick Match and launcher-started games show no room to ask in.
                let dialog = frontend
                    .network_setup_protocol
                    .as_ref()
                    .is_none_or(|setup| setup.offers_map_retry());
                if dialog
                    && !crate::app::shell_network_setup::missing_map_download_agreed(
                        frontend.multiplayer_setup.as_ref(),
                    )
                    && self.ask_before_download()
                {
                    set_network_map_progress(
                        &mut frontend.network_setup_protocol,
                        &match_state.session,
                        None,
                    );
                    let metadata = match_state
                        .session
                        .network_map_metadata()
                        .expect("transfer metadata");
                    // Only custom maps are kept (`keep_for_choose_map`).
                    let offer = if metadata.official {
                        "VERA:MissingMapOffer"
                    } else {
                        "VERA:MissingMapOfferKept"
                    };
                    let message = crate::i18n::tr_count(
                        offer,
                        metadata.player_capacity,
                        &[
                            ("size", &(metadata.byte_length.max(0) as u32).div_ceil(1024)),
                            ("map", &metadata.display_name),
                        ],
                    );
                    let name = metadata.display_name.clone();
                    crate::app::shell_network_setup::offer_missing_map(
                        &platform.window,
                        frontend,
                        dialogs,
                        shell_layout,
                        match_state,
                        name,
                        message,
                        "VERA:Download",
                    );
                }
            }
            http::Response::MapUploaded { completed, .. } => {
                let transfer = self.transfer.as_mut().unwrap();
                ensure!(
                    completed == (transfer.offset + MAP_CHUNK_BYTES).min(total),
                    "upload offset differs"
                );
                transfer.advanced_to(completed);
                set_network_map_progress(
                    &mut frontend.network_setup_protocol,
                    &match_state.session,
                    Some((completed as u32, total as u32)),
                );
                if completed == total {
                    if resource == TransferResource::Preview {
                        let config = config
                            .game_config()
                            .ok_or_else(|| anyhow!("no asset directory"))?;
                        let source = crate::map::source::transfer_file_source(
                            &crate::map::source::random_map_dir(&config.paths.ra2_dir)
                                .join(crate::map::skirmish_scenarios::RANDMAP_PREVIEW),
                            resource,
                        )?;
                        ensure!(
                            source.physical_identity() == Some((total, digest)),
                            "preview changed during upload"
                        );
                        match_state
                            .session
                            .accept_network_random_map_preview(&key.digest, source)?;
                    }
                    self.finish_resource(
                        frontend,
                        dialogs,
                        shell_layout,
                        maps,
                        &platform.window,
                        match_state,
                        rules_source,
                        shell_rules,
                        process_assets,
                        strings,
                        renderer,
                        resource,
                    )?;
                }
            }
            http::Response::MapChunk {
                digest: received,
                total: received_total,
                offset,
                bytes,
                complete,
                ..
            } => {
                let transfer = self.transfer.as_mut().unwrap();
                transfer.append_chunk(key, &received, received_total, offset, &bytes, complete)?;
                set_network_map_progress(
                    &mut frontend.network_setup_protocol,
                    &match_state.session,
                    Some((transfer.offset as u32, total as u32)),
                );
                if complete && resource == TransferResource::Rules {
                    service.request_official_pack(
                        self.generation,
                        &transfer.active,
                        &match_state.session,
                        config,
                        Some(std::mem::take(&mut transfer.bytes)),
                    )?;
                    transfer.in_flight = true;
                } else if complete {
                    service.request_map(
                        self.generation,
                        &transfer.active,
                        http::MapIo::InstallMap {
                            resource,
                            directory: transfer.directory.clone(),
                            digest: digest.to_owned(),
                            total,
                            bytes: std::mem::take(&mut transfer.bytes),
                        },
                    )?;
                    transfer.in_flight = true;
                }
            }
            http::Response::MapPending { .. } => {
                let transfer = self.transfer.as_mut().unwrap();
                transfer.in_flight = false;
                transfer.retry_at = Instant::now() + Duration::from_secs(2);
            }
            http::Response::MapFailure { retryable, .. } => {
                self.transfer
                    .as_mut()
                    .unwrap()
                    .retry_after_failure(retryable)?;
            }
            _ => {}
        }
        Ok(())
    }
}
pub(super) fn response(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    platform: &PlatformState,
    config: &crate::app::config::Config,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
    response: http::Response,
) {
    let mut transfers = std::mem::take(&mut service.maps);
    if let Err(error) = transfers.response(
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        maps,
        platform,
        config,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        renderer,
        service,
        response,
    ) {
        log::warn!("Online room file transfer failed: {error:#}");
        transfers.fail(
            frontend,
            dialogs,
            shell_layout,
            maps,
            &platform.window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    service.maps = transfers;
}
pub(super) fn available(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
    digest: &str,
    total: usize,
) {
    let room = super::super::lobby::current_channel(frontend.wol.as_ref())
        .map(|channel| channel.name.clone());
    let mut transfers = std::mem::take(&mut service.maps);
    if transfers
        .heard_available(
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            renderer,
            room,
            digest,
            total,
        )
        .is_err()
    {
        transfers.fail(
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    service.maps = transfers;
    if service.maps.key.as_ref().is_some_and(|key| {
        key.digest == digest && key.total == total
            || key.random.as_ref().is_some_and(|r| {
                r.preview.source_sha256 == digest && r.preview.byte_length == total
            })
    }) {
        if service.maps.failed && !match_state.session.host() {
            service.maps.key = None;
        }
        if let Some(transfer) = service.maps.transfer.as_mut() {
            transfer.retry_at = Instant::now();
        }
    }
}

impl Transfers {
    /// VERA asks first: a guest whose cache misses the room's map holds its
    /// download until the player agrees. Seeds and generated previews are
    /// not maps the player keeps, so they never ask.
    fn ask_before_download(&mut self) -> bool {
        let ask = self.key.as_ref().is_some_and(|key| key.random.is_none())
            && self.transfer.as_ref().is_some_and(|transfer| {
                transfer.resource == TransferResource::Map
                    && matches!(transfer.direction, Direction::Download)
            });
        self.asking |= ask;
        ask
    }
    /// The player agreed: the download starts now, with its full deadline.
    fn agreed_to_download(&mut self) {
        self.asking = false;
        if let Some(transfer) = self.transfer.as_mut() {
            let now = Instant::now();
            transfer.retry_at = now;
            transfer.deadline = now + MAP_PROGRESS_TIMEOUT;
        }
    }
}

impl Transfer {
    /// Only an accepted chunk gives the next chunk another full idle interval.
    fn advanced_to(&mut self, completed: usize) {
        self.offset = completed;
        self.in_flight = false;
        self.retries = 0;
        self.deadline = Instant::now() + MAP_PROGRESS_TIMEOUT;
    }

    /// A dropped connection retries, less often each time, until the
    /// transfer's deadline rather than failing on a short drop.
    fn retry_after_failure(&mut self, retryable: bool) -> Result<()> {
        ensure!(retryable, "map transfer failed");
        self.retries = self.retries.saturating_add(1);
        self.in_flight = false;
        self.retry_at = Instant::now() + Duration::from_secs((1 << self.retries.min(4)).min(15));
        Ok(())
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn battle_room(host: bool) -> (MatchSession, crate::rules::room_inis::OfficialRuleset) {
        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(fixture["launch"].clone()).unwrap();
        launch.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(1).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch, host, None, false)
            .unwrap();
        let pin: crate::rules::room_inis::OfficialRuleset = serde_json::from_value(
            crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json")["pin"].clone(),
        )
        .unwrap();
        session.select_official_ruleset(pin.clone()).unwrap();
        (session, pin)
    }

    #[test]
    fn a_guest_with_the_map_waits_to_accept_while_the_rules_cache_is_being_checked() {
        let (mut session, pin) = battle_room(false);
        let local = session.network_setup().unwrap().local_player_index;
        let metadata = crate::app::match_runtime::session::NetworkMapMetadata {
            display_name: "Test map".into(),
            player_capacity: session.network_setup_capacity().unwrap(),
            official: true,
            byte_length: 1,
            digest: "map".into(),
            source_sha256: "11".repeat(32),
            effective_digest: "22".repeat(32),
        };
        session
            .accept_network_map_metadata(metadata.clone(), None, true)
            .unwrap();
        session
            .accept_verified_network_map_source(
                crate::map::source::LoadedMapSource::Loose {
                    path: "test.map".into(),
                    payload_len: 1,
                    source_sha256: metadata.source_sha256,
                    cache_lease: Default::default(),
                },
                metadata.effective_digest,
            )
            .unwrap();
        session.set_network_map_status(local, 1).unwrap();
        let (mut service, _, _) = super::super::completion_tests::control_service(None);
        let accepted = serde_json::json!({"launch": session.network_setup().unwrap()});
        assert!(super::super::requests::local_choices_match(
            &session, &accepted
        ));
        service.room.accepted_event = Some(serde_json::json!({
            "options": accepted, "revision": 1, "official_ruleset": pin
        }));
        service.maps.transfer = Some(Transfer {
            in_flight: true,
            ..download(TransferResource::Rules)
        });
        let mut visit = WolVisit::open(false);
        visit.provider = crate::app::shell_wol::WolProvider::Online;
        visit.live_service = Some(service);
        assert_eq!(session.network_map_status(local), Some(1));
        assert!(!super::super::requests::local_options_ready(
            Some(&visit),
            &session
        ));
    }

    #[test]
    fn changing_mode_on_the_same_map_retires_the_pending_or_loaded_rules() {
        let (mut session, pin) = battle_room(true);
        let file = session
            .network_setup()
            .unwrap()
            .selected_map_file
            .clone()
            .unwrap();
        let fixture = crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json");
        let bytes = fixture["pack"].as_str().unwrap();
        let battle = Arc::new(
            pin.verify_download(bytes.as_bytes(), "MPBattleMD.ini")
                .unwrap(),
        );
        session.accept_room_inis(battle.clone()).unwrap();
        let ffa = crate::skirmish_launch::SkirmishLaunchMode::stock(2).unwrap();
        session.select_network_map(ffa.clone(), file, 8).unwrap();
        assert!(session.official_ruleset().is_none());
        assert!(session.verified_room_inis().is_none());
        assert!(session.accept_room_inis(battle.clone()).is_err());

        let name = ffa.override_file.to_ascii_lowercase();
        let replacement = bytes.replace("mpbattlemd.ini", &name);
        let mut next = pin;
        next.files[3].as_mut().unwrap().name = name;
        next.byte_length = replacement.len();
        next.source_sha256 = crate::util::sha256::sha256_hex(replacement.as_bytes());
        session.select_official_ruleset(next.clone()).unwrap();
        assert!(session.accept_room_inis(battle).is_err());
        let pack = next
            .verify_download(replacement.as_bytes(), &ffa.override_file)
            .unwrap();
        session.accept_room_inis(Arc::new(pack)).unwrap();
    }

    #[test]
    fn returning_to_the_confirmed_mode_after_a_refused_change_recovers_without_an_options_event() {
        let (mut session, pin) = battle_room(true);
        let (mut service, input, _) = super::super::completion_tests::control_service(None);
        let mut options: super::super::wire::Options = serde_json::from_value(
            crate::test_fixture::json("tests/fixtures/lobby/options.json")["rooms"]["cooperative"]
                .clone(),
        )
        .unwrap();
        options.launch = session.network_setup().unwrap().clone();
        options.cooperative_campaign = None;
        let battle = options.launch.mode.clone();
        let file = options.launch.selected_map_file.clone().unwrap();
        let accepted = super::super::canonical_options(&options).unwrap();
        let event =
            serde_json::json!({"options": accepted, "revision": 4, "official_ruleset": pin});
        service.room.accepted_event = Some(event.clone());
        service.revision = 4;
        let fixture = crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json");
        let bytes = fixture["pack"].as_str().unwrap().as_bytes();
        let pack = Arc::new(pin.verify_download(bytes, &battle.override_file).unwrap());
        session.accept_room_inis(pack.clone()).unwrap();
        let previous_key = || Key {
            host: true,
            rules: Some(pin.manifest()),
            room: "room".into(),
            digest: options.map_metadata.source_sha256.clone(),
            total: shared_maps::transfer_length(&options.map_metadata).unwrap(),
            effective_digest: options.map_metadata.effective_digest.clone(),
            random: None,
        };
        service.maps.select_map(previous_key(), false);
        service.maps.complete = true;
        let publication = || match input.try_recv().unwrap() {
            http::Request::Command {
                id,
                operation: "options",
                ..
            } => id,
            _ => panic!("expected room options"),
        };
        let ffa = crate::skirmish_launch::SkirmishLaunchMode::stock(2).unwrap();
        session
            .select_network_map(ffa.clone(), file.clone(), 8)
            .unwrap();
        let mut other = options.clone();
        other.launch.mode = ffa;
        service.publish_room_options(other);
        let refused = publication();
        service.note_room_options_failure(refused, http::CommandFailure::Retryable, Instant::now());

        // The lobby canonicalizes these flags before comparing settings.
        let mut local_battle = battle.clone();
        local_battle.allies_allowed = !battle.allies_allowed;
        session
            .select_network_map(local_battle.clone(), file, 8)
            .unwrap();
        let mut returned = options.clone();
        returned.launch.mode = local_battle;
        service.publish_room_options(returned);
        let acknowledged = publication();
        assert!(
            service
                .complete_room_publication(refused, &session)
                .is_none()
        );
        assert!(session.official_ruleset().is_none());
        let recovered = service
            .complete_room_publication(acknowledged, &session)
            .unwrap();
        assert_eq!(recovered, event);
        let confirmed: super::super::wire::OptionsEvent =
            serde_json::from_value(recovered).unwrap();
        session
            .apply_published_mode(&confirmed.options.launch.mode)
            .unwrap();
        service
            .maps
            .select_official_ruleset(&mut session, confirmed.official_ruleset)
            .unwrap();
        assert_eq!(session.official_ruleset(), Some(&pin));
        assert_eq!(session.network_setup().unwrap().mode, battle);
        assert!(session.verified_room_inis().is_none());
        assert!(service.maps.select_map(previous_key(), false));
        assert_eq!(service.maps.next_resource, Some(TransferResource::Rules));
        assert!(!service.maps.complete);
        session.accept_room_inis(pack).unwrap();
        service.publish_room_options(options);
        assert!(
            service
                .complete_room_publication(publication(), &session)
                .is_none()
        );
    }

    #[test]
    fn a_map_the_lobby_already_holds_spares_only_that_rooms_upload() {
        let digest = "a".repeat(64);
        let mut maps = Transfers {
            key: Some(Key {
                host: false,
                rules: None,
                room: "room".into(),
                digest: digest.clone(),
                total: 9,
                effective_digest: "b".repeat(64),
                random: None,
            }),
            ..Default::default()
        };
        assert!(!maps.lobby_holds(TransferResource::Map));
        // Heard with the host's settings, before its upload began.
        maps.available = Some(("room".into(), digest.clone(), 9));
        assert!(maps.lobby_holds(TransferResource::Map));
        assert!(!maps.lobby_holds(TransferResource::Preview));
        maps.available = Some(("another room".into(), digest.clone(), 9));
        assert!(!maps.lobby_holds(TransferResource::Map));
        maps.available = Some(("room".into(), digest.clone(), 10));
        assert!(!maps.lobby_holds(TransferResource::Map));
        // Another map's settings drop it, so choosing this map again uploads
        // unless the lobby says again that it holds it.
        let key = maps.key.take().unwrap();
        maps.available = Some(("room".into(), digest, 9));
        maps.forget_other_available(&key);
        maps.key = Some(key);
        assert!(maps.lobby_holds(TransferResource::Map));
        let other = Key {
            host: false,
            rules: None,
            room: "room".into(),
            digest: "c".repeat(64),
            total: 9,
            effective_digest: "b".repeat(64),
            random: None,
        };
        maps.forget_other_available(&other);
        assert!(maps.available.is_none());
    }
    #[test]
    fn a_rematch_checks_the_map_a_match_end_dropped_without_uploading_it() {
        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(fixture["launch"].clone()).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch.clone(), true, None, false)
            .unwrap();
        let directory = crate::map::source::test_support::TestDirectory::new("rematch-map");
        directory.write(
            "room.map",
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n",
        );
        let source = crate::map::source::transfer_file_source(
            &directory.path().join("room.map"),
            TransferResource::Map,
        )
        .unwrap();
        let (total, digest) = source.physical_identity().unwrap();
        let digest = digest.to_owned();
        let metadata = crate::app::match_runtime::session::NetworkMapMetadata {
            display_name: "Room map".into(),
            player_capacity: 8,
            official: false,
            byte_length: total as i32,
            digest: "Room".into(),
            source_sha256: digest.clone(),
            effective_digest: "b".repeat(64),
        };
        session
            .accept_network_map_metadata(metadata.clone(), None, true)
            .unwrap();
        session
            .accept_external_network_map_source(source, "b".repeat(64))
            .unwrap();
        let mut maps = Transfers {
            key: Some(Key {
                host: false,
                rules: None,
                room: "room".into(),
                digest: digest.clone(),
                total,
                effective_digest: "b".repeat(64),
                random: None,
            }),
            available: Some(("room".into(), digest, total)),
            complete: true,
            ..Default::default()
        };
        maps.recheck_lost_source(&session, false);
        assert!(maps.complete && maps.next_resource.is_none());
        // The match ends, then the reopened room brings back its setup and
        // the same map: none of that restores the dropped source.
        session.return_to_network_lobby();
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        session
            .accept_network_map_metadata(metadata, None, true)
            .unwrap();
        assert!(session.network_local_map_source().is_none());
        maps.recheck_lost_source(&session, false);
        assert!(!maps.complete);
        assert_eq!(maps.next_resource, Some(TransferResource::Map));
        assert!(maps.lobby_holds(TransferResource::Map));
    }
    fn download(resource: TransferResource) -> Transfer {
        let now = Instant::now();
        Transfer {
            resource,
            direction: Direction::Download,
            bytes: Vec::new(),
            offset: 0,
            in_flight: false,
            retry_at: now,
            deadline: now,
            retries: 0,
            active: Arc::new(()),
            directory: PathBuf::new(),
        }
    }
    #[test]
    fn a_guest_missing_the_map_waits_for_its_answer_before_downloading() {
        let now = Instant::now();
        let mut maps = Transfers {
            key: Some(Key {
                host: false,
                rules: None,
                room: "room".into(),
                digest: "a".repeat(64),
                total: 9,
                effective_digest: "b".repeat(64),
                random: None,
            }),
            transfer: Some(download(TransferResource::Map)),
            ..Default::default()
        };
        assert!(maps.ask_before_download());
        assert!(maps.asking);
        maps.agreed_to_download();
        assert!(!maps.asking);
        assert!(maps.transfer.as_ref().unwrap().deadline > now);
        // A host's upload never asks.
        maps.transfer.as_mut().unwrap().direction = Direction::Upload;
        assert!(!maps.ask_before_download());
        // Nor does a generated map's seed.
        maps.transfer = Some(download(TransferResource::Seed));
        assert!(!maps.ask_before_download());
    }
    #[test]
    fn retry_in_the_same_room_starts_a_fresh_attempt_for_the_selected_map() {
        let map = |room: &str| Key {
            host: false,
            rules: None,
            room: room.into(),
            digest: "a".repeat(64),
            total: 9,
            effective_digest: "b".repeat(64),
            random: None,
        };
        let mut maps = Transfers::default();
        assert!(maps.select_map(map("room"), false));
        let first = maps.generation;
        // Source checking and final verification can fail outside the chunk phase.
        assert!(maps.transfer.is_none());
        assert!(matches!(
            maps.stop_failed(Some("Room map")),
            Some(FailureNotice::Retry("Room map"))
        ));
        assert!(!maps.select_map(map("room"), false));
        assert!(maps.failed && maps.next_resource.is_none());
        assert!(!maps.select_map(map("room"), true));
        assert!(!maps.failed && maps.next_resource == Some(TransferResource::Map));
        let retried = maps.generation;
        maps.transfer = Some(download(TransferResource::Map));
        assert!(maps.transfer_for_response(first).is_none());
        assert!(maps.transfer_for_response(retried).is_some());
        let mut replacement = map("room");
        replacement.digest = "c".repeat(64);
        assert!(
            maps.select_map(replacement, true),
            "dismiss the old map's offer"
        );
        maps.transfer = Some(download(TransferResource::Map));
        assert!(maps.transfer_for_response(retried).is_none());
        assert!(maps.select_map(map("other room"), true));
    }
    #[test]
    fn a_dropped_connection_keeps_a_map_transfer_retrying() {
        let now = Instant::now();
        let mut transfer = Transfer {
            active: Arc::new(()),
            resource: TransferResource::Map,
            direction: Direction::Download,
            bytes: Vec::new(),
            offset: 0,
            in_flight: true,
            retry_at: now,
            deadline: now + MAP_PROGRESS_TIMEOUT,
            retries: 0,
            directory: PathBuf::new(),
        };
        for _ in 0..6 {
            transfer.retry_after_failure(true).unwrap();
        }
        assert!(!transfer.in_flight);
        assert!(transfer.retry_at <= Instant::now() + Duration::from_secs(15));
        assert!(transfer.retry_after_failure(false).is_err());
    }
    #[test]
    fn authored_campaign_rules_can_sync_before_the_campaign_map_is_ready() {
        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        use crate::sim::campaign_carry_over::StageCarryOver;
        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let launch = serde_json::from_value(fixture["launch"].clone()).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        let room = serde_json::from_value(serde_json::json!({"series":"Test","stage":"First","manifest_sha256":"a".repeat(64),
            "map_sha256":"b".repeat(64),"effective_map_digest":"c".repeat(64),"attempt":1,"player_limit":2,"difficulty":1,
            "playing_sources":[{"player":"Guest","role":"A"},{"player":"Host","role":"B"}],"carry_over":StageCarryOver::default()})).unwrap();
        session.accept_campaign_room(Some(room), 2).unwrap();
        let battle = crate::skirmish_launch::SkirmishLaunchMode::stock(1).unwrap();
        session.apply_published_mode(&battle).unwrap();
        let pin: crate::rules::room_inis::OfficialRuleset = serde_json::from_value(
            crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json")["pin"].clone(),
        )
        .unwrap();
        session.select_official_ruleset(pin).unwrap();
        assert!(session.network_map_metadata().is_none());
        let (source, transferred_map_bytes, effective) = Key::selection(&session).unwrap().unwrap();
        assert_eq!(
            (source, transferred_map_bytes, effective),
            ("b".repeat(64).as_str(), 0, "c".repeat(64).as_str())
        );
        assert!(session.verified_room_inis().is_none());
    }

    #[test]
    fn official_inis_use_their_own_digest_and_cancel_stale_chunks_when_the_host_changes() {
        let bytes = vec![3; MAP_CHUNK_BYTES + 2];
        let manifest = crate::rules::room_inis::RoomIniManifest {
            source_sha256: crate::util::sha256::sha256_hex(&bytes),
            byte_length: bytes.len(),
        };
        let selection = |host| Key {
            host,
            rules: Some(manifest.clone()),
            room: "room".into(),
            digest: "a".repeat(64),
            total: 9,
            effective_digest: "b".repeat(64),
            random: None,
        };
        let mut transfers = Transfers::default();
        transfers.select_map(selection(false), false);
        assert_eq!(transfers.next_resource, Some(TransferResource::Rules));
        let generation = transfers.generation;
        let key = selection(false);
        let mut file = download(TransferResource::Rules);
        assert!(
            file.append_chunk(
                &key,
                &key.digest,
                bytes.len(),
                0,
                &bytes[..MAP_CHUNK_BYTES],
                false
            )
            .is_err()
        );
        for (index, chunk) in bytes.chunks(MAP_CHUNK_BYTES).enumerate() {
            file.append_chunk(
                &key,
                &manifest.source_sha256,
                bytes.len(),
                index * MAP_CHUNK_BYTES,
                chunk,
                index == 1,
            )
            .unwrap();
        }
        manifest.verify(&file.bytes).unwrap();
        transfers.transfer = Some(file);
        assert!(transfers.select_map(selection(true), false));
        assert!(transfers.transfer_for_response(generation).is_none());
        assert!(matches!(
            transfers.stop_failed(Some("map")),
            Some(FailureNotice::Notice("VERA:OfficialInisUnavailable"))
        ));
    }

    #[test]
    fn official_rules_lookup_fails_fast_when_room_edition_differs_from_client() {
        use crate::assets::asset_manager::{
            AssetManager, MediaArchiveMode, test_support::audio_test_install,
        };
        use crate::rules::room_inis::OfficialRuleset;
        use crate::util::{
            base64::base64_encode,
            ini_roots::{IniProfile, IniRootConfig},
            sha256::sha256_hex,
        };

        let make_pin = |edition_ra2: bool| {
            let (version, mode_name, entries): (&str, &str, [(&str, &[u8]); 4]) = if edition_ra2 {
                (
                    "ra2-1.006-v1",
                    "MPBattle.ini",
                    [
                        ("rules.ini", b"[General]\nBuildSpeed=.7\n"),
                        ("art.ini", b"[Art]\nA=1\n"),
                        ("ai.ini", b"[AI]\nA=1\n"),
                        ("mpbattle.ini", b"[MultiplayerDialogSettings]\nAlliesAllowed=yes\n"),
                    ],
                )
            } else {
                (
                    "yr-1.001-v1",
                    "MPBattleMD.ini",
                    [
                        ("rulesmd.ini", b"[General]\nBuildSpeed=.7\n"),
                        ("artmd.ini", b"[Art]\nA=1\n"),
                        ("aimd.ini", b"[AI]\nA=1\n"),
                        ("mpbattlemd.ini", b"[MultiplayerDialogSettings]\nAlliesAllowed=yes\n"),
                    ],
                )
            };
            let mut files = Vec::new();
            let mut roots = Vec::new();
            let mut names = Vec::new();
            for (name, bytes) in entries {
                names.push(name.to_owned());
                files.push(serde_json::json!({
                    "name": name,
                    "source_sha256": sha256_hex(bytes),
                    "byte_length": bytes.len(),
                }));
                roots.push(serde_json::json!({ "file": base64_encode(bytes) }));
            }
            names.push("langrule.ini".to_owned());
            files.push(serde_json::Value::Null);
            roots.push(serde_json::Value::Null);
            let bytes = format!(
                "{{\"version\":1,\"names\":{},\"roots\":{},\"includes\":{{}},\"mod_rules\":false}}",
                serde_json::to_string(&names).unwrap(),
                serde_json::to_string(&roots).unwrap(),
            )
            .into_bytes();
            let pin: OfficialRuleset = serde_json::from_value(serde_json::json!({
                "version": version,
                "source_sha256": sha256_hex(&bytes),
                "byte_length": bytes.len(),
                "files": files,
            }))
            .unwrap();
            (pin, mode_name)
        };

        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let setup_for = |edition_ra2: bool| {
            let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
                serde_json::from_value(fixture["launch"].clone()).unwrap();
            launch.mode = if edition_ra2 {
                crate::skirmish_launch::SkirmishLaunchMode::stock_ra2(1).unwrap()
            } else {
                crate::skirmish_launch::SkirmishLaunchMode::stock(1).unwrap()
            };
            let (pin, _) = make_pin(edition_ra2);
            let mut session = MatchSession::default();
            session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch, false, None, false)
                .unwrap();
            session.select_official_ruleset(pin).unwrap();
            session
        };

        let yr_dir = audio_test_install("official-edition-yr");
        let yr_assets =
            AssetManager::with_mod(yr_dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mut yr_process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        yr_process.return_from_loading(yr_assets);

        let ra2_dir = audio_test_install("official-edition-ra2");
        let local_mix = crate::map::source::test_support::make_new_format_mix_bytes(&[
            ("rules.ini", b"[General]\nBuildSpeed=.7\n"),
            ("art.ini", b"[Art]\nA=1\n"),
            ("ai.ini", b"[AI]\nA=1\n"),
            ("mpbattle.ini", b"[MultiplayerDialogSettings]\nAlliesAllowed=yes\n"),
        ]);
        let ra2_mix = crate::map::source::test_support::make_new_format_mix_bytes(&[(
            "local.mix",
            local_mix.as_slice(),
        )]);
        let _ = std::fs::remove_file(ra2_dir.path().join("local.mix"));
        std::fs::write(ra2_dir.path().join("ra2.mix"), ra2_mix).unwrap();
        let ra2_assets =
            AssetManager::with_mod(ra2_dir.path(), None, MediaArchiveMode::STOCK_DIGITAL)
                .unwrap()
                .with_ini_roots(&IniRootConfig {
                    profile: IniProfile::Ra2,
                    ..Default::default()
                })
                .unwrap();
        let mut ra2_process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        ra2_process.return_from_loading(ra2_assets);

        let transfers = Transfers::default();
        // YR client refuses RA2 room without requesting a download.
        let mut ra2_session = setup_for(true);
        assert!(
            transfers
                .try_local_official_rules(&mut ra2_session, &yr_process)
                .is_err()
        );
        // RA2 client refuses YR room without requesting a download.
        let mut yr_session = setup_for(false);
        assert!(
            transfers
                .try_local_official_rules(&mut yr_session, &ra2_process)
                .is_err()
        );
        // Matching RA2 client assembles the official RA2 package locally.
        assert!(
            transfers
                .try_local_official_rules(&mut ra2_session, &ra2_process)
                .unwrap()
        );
        assert!(ra2_session.verified_room_inis().is_some());
    }

    #[test]
    fn download_rejects_oversized_or_duplicate_chunks_and_changed_identity_without_appending() {
        let key = Key {
            host: false,
            rules: None,
            room: "room".into(),
            digest: "a".repeat(64),
            total: MAP_CHUNK_BYTES + 2,
            effective_digest: "b".repeat(64),
            random: None,
        };
        let now = Instant::now();
        let mut transfer = Transfer {
            active: Arc::new(()),
            resource: TransferResource::Map,
            direction: Direction::Download,
            bytes: Vec::new(),
            offset: 0,
            in_flight: true,
            retry_at: now,
            deadline: now,
            retries: 0,
            directory: PathBuf::new(),
        };
        let (full, oversized) = (vec![1; MAP_CHUNK_BYTES], vec![1; MAP_CHUNK_BYTES + 1]);
        let (digest, total) = (&key.digest, key.total);
        assert!(
            transfer
                .append_chunk(&key, digest, total, 0, &oversized, false)
                .is_err()
        );
        assert_eq!(
            transfer.deadline, now,
            "invalid data cannot extend the transfer"
        );
        transfer
            .append_chunk(&key, digest, total, 0, &full, false)
            .unwrap();
        assert!(
            transfer.deadline >= now + MAP_PROGRESS_TIMEOUT,
            "verified progress renews the full wait"
        );
        assert!(
            transfer
                .append_chunk(&key, digest, total, 0, &full, false)
                .is_err()
        );
        let changed = "b".repeat(64);
        assert!(
            transfer
                .append_chunk(&key, &changed, total, MAP_CHUNK_BYTES, &[2, 3], true)
                .is_err()
        );
        assert_eq!(transfer.offset, MAP_CHUNK_BYTES);
        transfer
            .append_chunk(&key, digest, total, MAP_CHUNK_BYTES, &[2, 3], true)
            .unwrap();
        assert_eq!(&transfer.bytes[MAP_CHUNK_BYTES..], &[2, 3]);
    }

    /// The lobby keeps its own copies of a room's speeds, the rate it signs
    /// for each and the map chunk size; this file is what its tests compare.
    #[test]
    fn the_lobby_reads_the_games_speeds_rates_and_map_chunk() {
        let game_speeds: Vec<_> = (0..=u8::MAX)
            .filter(|&speed| crate::sim::game_options::is_selectable_game_speed(speed))
            .map(|speed| {
                // The lobby signs, as `tick_hz`, the PreCalcFrameRate the host
                // (the channel owner) sets for its speed.
                let timing = crate::net::lockstep::wol_start_timing(i32::from(speed), [0], true);
                serde_json::json!({"game_speed": speed, "tick_hz": timing.precalc_frame_rate})
            })
            .collect();
        crate::test_fixture::assert_sent_json(
            "tests/fixtures/lobby/game_contract.json",
            &serde_json::json!({
                "about": "Each Game Speed a room can select (`launch.options.game_speed`) \
                    with the rate a match at that speed runs at, which the lobby signs \
                    as the ordering certificate's `tick_hz`, and the map transfer's \
                    chunk size (docs/en/lobby-protocol.md). The game's test in \
                    src/app/shell_wol/live_service/maps.rs writes this file.",
                "game_speeds": game_speeds,
                "map_chunk_bytes": MAP_CHUNK_BYTES,
            }),
        );
    }
}
