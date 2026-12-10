//! Bounded LAN map/seed/preview delivery state machine (`Layer::Services`).
//!
//! VERA prefetches while setup is editable. Native file/preview requests
//! (5E7EB0/693B70/DD8A0) consume the same verified result before GO. This is a
//! VERA transport adaptation; no legacy file-transfer grammar is retained.
//! Admission belongs to LanService's current SessionScope and MatchSession.
//! Source decoding, generated W staging and cache installation share their
//! match-protocol invariants with WOL in `match_protocol::maps` and
//! `map::source`; UI/AppState orchestration lives in `lan_service_driver::maps`.

use crate::util::time::{Duration, Instant};
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

use anyhow::{Result, anyhow, ensure};

use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::match_protocol::maps::{self as shared, GeneratedMapManifest};
use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
use crate::map::source::{LoadedMapSource, LoadedTransferAsset, TransferMapSource, TransferResource};
use crate::net::lan_messages::SessionScope;

pub(crate) const MAGIC: &[u8; 4] = b"VLMP";
// 4 magic + kind + epoch16 + options revision8 + identity32 + resource + offset4.
const HEADER: usize = 66;
const CHUNK: usize = crate::net::lan_messages::LAN_MESSAGE_LEN - HEADER;
const WINDOW_PARTS: usize = 32;
const WINDOW_BYTES: usize = CHUNK * WINDOW_PARTS;
const MAX_PUMP_PACKETS: usize = 128;
const MAX_QUEUED_ASSET_PACKETS: usize = 256;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Asset {
    resource: TransferResource,
    digest: String,
    total: usize,
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    scope: SessionScope,
    identity: [u8; 32],
    host: bool,
    effective: String,
    generated: Option<GeneratedMapManifest>,
    assets: Vec<Asset>,
}

impl Key {
    fn selected(
        session: &MatchSession,
        scope: SessionScope,
        generated: Option<GeneratedMapManifest>,
    ) -> Result<Self> {
        ensure!(
            scope.epoch != [0; 16] && scope.revision > 0,
            "map transfer has no admitted options scope"
        );
        let launch = session
            .network_setup()
            .ok_or_else(|| anyhow!("map transfer has no setup"))?;
        let file = launch
            .selected_map_file
            .as_deref()
            .ok_or_else(|| anyhow!("map transfer has no selection"))?;
        crate::map::source::validate_network_map_name(file)?;
        let metadata = session
            .network_map_metadata()
            .ok_or_else(|| anyhow!("map transfer has no metadata"))?;
        // `Transfers::select` checks the manifest against the selection
        // (`shared::accept_generated_manifest`) before it keeps this key.
        let total = shared::transfer_length(metadata)?;
        let mut assets = vec![Asset {
            resource: if crate::map::rmg::is_seed_selection(file) {
                TransferResource::Seed
            } else {
                TransferResource::Map
            },
            digest: metadata.source_sha256.clone(),
            total,
        }];
        if let Some(manifest) = &generated {
            assets.push(Asset {
                resource: TransferResource::Preview,
                digest: manifest.preview.source_sha256.clone(),
                total: manifest.preview.byte_length,
            });
        }
        if let Some(rules) = session.room_inis() {
            ensure!(rules.valid(), "invalid room rules manifest");
            assets.insert(
                0,
                Asset {
                    resource: TransferResource::Rules,
                    digest: rules.source_sha256.clone(),
                    total: rules.byte_length,
                },
            );
        }
        let mut digest = crate::util::sha256::Sha256::new();
        digest.update(&serde_json::to_vec(&(
            file,
            &metadata.source_sha256,
            total,
            &metadata.effective_digest,
            &metadata.digest,
            metadata.player_capacity,
            &generated,
            session.room_inis(),
        ))?);
        let identity = digest.finalize();
        Ok(Self {
            scope,
            identity,
            host: session.host(),
            effective: metadata.effective_digest.clone(),
            generated,
            assets,
        })
    }

    fn asset(&self, resource: TransferResource) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.resource == resource)
    }
}

fn resource_index(resource: TransferResource) -> usize {
    match resource {
        TransferResource::Map => 0,
        TransferResource::Seed => 1,
        TransferResource::Preview => 2,
        TransferResource::Rules => 3,
    }
}

#[derive(Clone, Copy)]
enum PacketKind {
    Request,
    Chunk,
}
struct Packet<'a> {
    kind: PacketKind,
    scope: SessionScope,
    identity: [u8; 32],
    resource: TransferResource,
    offset: usize,
    bytes: &'a [u8],
}

impl Packet<'_> {
    fn matches_key(&self, key: &Key) -> bool {
        self.scope == key.scope && self.identity == key.identity
    }

    fn decode(bytes: &[u8]) -> Result<Packet<'_>> {
        ensure!(
            bytes.len() >= HEADER
                && bytes.len() <= crate::net::lan_messages::LAN_MESSAGE_LEN
                && bytes.starts_with(MAGIC),
            "invalid LAN asset packet"
        );
        let kind = match bytes[4] {
            0 => PacketKind::Request,
            1 => PacketKind::Chunk,
            _ => anyhow::bail!("invalid LAN asset packet kind"),
        };
        let resource = match bytes[61] {
            0 => TransferResource::Map,
            1 => TransferResource::Seed,
            2 => TransferResource::Preview,
            3 => TransferResource::Rules,
            _ => anyhow::bail!("invalid LAN asset resource"),
        };
        ensure!(
            match kind {
                PacketKind::Request => bytes.len() == HEADER,
                PacketKind::Chunk => bytes.len() > HEADER,
            },
            "invalid LAN asset packet size"
        );
        Ok(Packet {
            kind,
            scope: SessionScope {
                epoch: bytes[5..21].try_into()?,
                revision: u64::from_le_bytes(bytes[21..29].try_into()?),
            },
            identity: bytes[29..61].try_into()?,
            resource,
            offset: u32::from_le_bytes(bytes[62..66].try_into()?) as usize,
            bytes: &bytes[HEADER..],
        })
    }

    fn encode(
        kind: PacketKind,
        key: &Key,
        resource: TransferResource,
        offset: usize,
        bytes: &[u8],
    ) -> Result<Vec<u8>> {
        ensure!(
            bytes.len() <= CHUNK && offset <= u32::MAX as usize,
            "LAN asset packet exceeds its bound"
        );
        let mut packet = Vec::with_capacity(HEADER + bytes.len());
        packet.extend_from_slice(MAGIC);
        packet.push(match kind {
            PacketKind::Request => 0,
            PacketKind::Chunk => 1,
        });
        packet.extend_from_slice(&key.scope.epoch);
        packet.extend_from_slice(&key.scope.revision.to_le_bytes());
        packet.extend_from_slice(&key.identity);
        packet.push(resource_index(resource) as u8);
        packet.extend_from_slice(&(offset as u32).to_le_bytes());
        packet.extend_from_slice(bytes);
        Ok(packet)
    }
}

struct Download {
    asset: Asset,
    bytes: Vec<u8>,
    parts: Vec<Option<Vec<u8>>>,
    requested: bool,
}

impl Download {
    fn new(asset: Asset) -> Self {
        let count = asset.total.div_ceil(CHUNK).min(WINDOW_PARTS);
        Self {
            bytes: Vec::with_capacity(asset.total),
            asset,
            parts: vec![None; count],
            requested: false,
        }
    }

    fn receive(&mut self, offset: usize, bytes: &[u8]) -> Result<bool> {
        if offset < self.bytes.len() {
            return Ok(false);
        }
        ensure!(self.requested, "unsolicited LAN asset window");
        let relative = offset - self.bytes.len();
        ensure!(
            relative % CHUNK == 0 && relative / CHUNK < self.parts.len(),
            "LAN asset chunk is outside the requested window"
        );
        let count = CHUNK.min(self.asset.total.saturating_sub(offset));
        ensure!(
            count > 0 && bytes.len() == count,
            "LAN asset chunk has a different size"
        );
        let index = relative / CHUNK;
        if let Some(previous) = &self.parts[index] {
            ensure!(previous == bytes, "LAN asset duplicate changed its bytes");
        } else {
            self.parts[index] = Some(bytes.to_vec());
        }
        if self.parts.iter().any(Option::is_none) {
            return Ok(false);
        }
        for part in &mut self.parts {
            self.bytes
                .extend_from_slice(&part.take().expect("complete asset window"));
        }
        self.requested = false;
        let remaining = self.asset.total - self.bytes.len();
        self.parts = vec![None; remaining.div_ceil(CHUNK).min(WINDOW_PARTS)];
        Ok(remaining == 0)
    }

    fn completed_bytes(&self) -> usize {
        self.bytes.len()
            + self
                .parts
                .iter()
                .filter_map(Option::as_ref)
                .map(Vec::len)
                .sum::<usize>()
    }
}

struct SendWindow {
    resource: TransferResource,
    base: usize,
    next: usize,
    end: usize,
}
struct Peer {
    endpoint: SocketAddrV4,
    next_offsets: [usize; 4],
    window: Option<SendWindow>,
}

enum JobAction {
    Read(TransferMapSource),
    Cached(PathBuf),
    Install(PathBuf, Vec<u8>),
}
struct Job {
    generation: u64,
    asset: Asset,
    action: JobAction,
}
enum IoValue {
    Bytes(Vec<u8>),
    Cached(Option<LoadedTransferAsset>),
    Installed(LoadedTransferAsset),
}
struct Completion {
    generation: u64,
    resource: TransferResource,
    result: Result<IoValue, ()>,
}
struct Worker {
    requests: SyncSender<Job>,
    responses: Receiver<Completion>,
}
impl Worker {
    fn new() -> Result<Self> {
        let (input, incoming) = mpsc::sync_channel::<Job>(1);
        let (output, responses) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("lan-map-assets".into())
            .spawn(move || {
                while let Ok(job) = incoming.recv() {
                    let asset = &job.asset;
                    let result = match job.action {
                        JobAction::Read(source) => source
                            .read(&asset.digest, asset.total)
                            .map(IoValue::Bytes)
                            .map_err(|_| ()),
                        JobAction::Cached(directory) => Ok(IoValue::Cached(
                            crate::map::source::load_received_asset(
                                &directory,
                                &asset.digest,
                                asset.total,
                                asset.resource,
                            )
                            .ok(),
                        )),
                        JobAction::Install(directory, bytes) => {
                            crate::map::source::install_received_asset(
                                &directory,
                                bytes,
                                &asset.digest,
                                asset.total,
                                asset.resource,
                            )
                            .map(IoValue::Installed)
                            .map_err(|_| ())
                        }
                    };
                    if output
                        .send(Completion {
                            generation: job.generation,
                            resource: asset.resource,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            requests: input,
            responses,
        })
    }
}

/// Higher-layer side effects that `Transfers::step_state` asks the driver to
/// execute synchronously before resuming.
pub(crate) enum MapPumpAction {
    /// Show a room notice in the setup dialog (e.g. `"VERA:SyncingHostInis"`).
    RoomNotice(&'static str),
    /// Update the guest's map transfer progress bar.
    Progress(Option<(u32, u32)>),
    /// Resolve `local_transfer_source(resource)` and pass the result to
    /// [`Transfers::provide_local_source`].
    NeedLocalSource { resource: TransferResource },
    /// Resolve `local_transfer_source(Preview)` and pass the result to
    /// [`Transfers::provide_host_preview`].
    NeedHostPreview { bytes: Vec<u8> },
    /// Install `loaded` through `accept_transfer_asset` and then call
    /// [`Transfers::advance_after_resource`].
    AcceptTransferAsset {
        loaded: LoadedTransferAsset,
        resource: TransferResource,
        generated: Option<GeneratedMapManifest>,
    },
    /// Every resource is verified. Verify the selected-mode setup agreement,
    /// call `accept_network_map_source(..., effective)`, and finish with
    /// [`Transfers::mark_finalized`].
    Finalize { effective: String },
}

#[derive(Default)]
enum Flow {
    #[default]
    Idle,
    Inspect,
    AwaitingDriver,
    AwaitRead(TransferResource),
    AwaitCache(TransferResource),
    Download(Download),
    AwaitInstall(TransferResource),
    InstallRules(Vec<u8>),
    Finalizing,
    Serving,
    Complete,
    Failed,
}

#[derive(Default)]
pub(crate) struct Transfers {
    generation: u64,
    key: Option<Key>,
    resource: usize,
    flow: Flow,
    worker: Option<Worker>,
    pending_job: Option<Job>,
    deadline: Option<Instant>,
    host_bytes: Vec<(TransferResource, Vec<u8>)>,
    peers: Vec<Peer>,
    next_peer: usize,
}

impl Transfers {
    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.key = None;
        self.resource = 0;
        self.flow = Flow::Idle;
        self.pending_job = None;
        self.deadline = None;
        self.worker = None;
        self.host_bytes.clear();
        self.peers.clear();
    }

    /// Select a new transfer scope/manifest. Returns `Ok(Some(total_bytes))`
    /// when a guest starts a new transfer and the UI should initialize its
    /// progress bar to `(0, total_bytes)`.
    pub(crate) fn select(
        &mut self,
        runtime: &mut MultiplayerShellRuntime,
        session: &mut MatchSession,
        scope: SessionScope,
        generated: Option<GeneratedMapManifest>,
    ) -> Result<Option<u32>> {
        let key = Key::selected(session, scope, generated)?;
        if self.key.as_ref() == Some(&key) {
            return Ok(None);
        }
        shared::accept_generated_manifest(
            runtime,
            session,
            self.key.as_ref().and_then(|key| key.generated.as_ref()),
            key.generated.as_ref(),
        )?;
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| anyhow!("LAN asset generation exhausted"))?;
        self.resource = 0;
        self.flow = Flow::Inspect;
        self.pending_job = None;
        self.deadline = Some(Instant::now() + TRANSFER_TIMEOUT);
        self.host_bytes.clear();
        self.peers.clear();
        let initial_total = (!key.host).then_some(key.assets[0].total as u32);
        self.key = Some(key);
        Ok(initial_total)
    }

    pub(crate) fn current_verified(&self, scope: SessionScope) -> bool {
        self.key.as_ref().is_some_and(|key| key.scope == scope)
            && matches!(self.flow, Flow::Serving | Flow::Complete)
    }

    pub(crate) fn has_active_work(&self) -> bool {
        self.key.is_some() || self.worker.is_some()
    }

    pub(crate) fn scope(&self) -> Option<SessionScope> {
        self.key.as_ref().map(|key| key.scope)
    }

    pub(crate) fn current_resource_is_rules(&self) -> bool {
        self.key
            .as_ref()
            .and_then(|key| key.assets.get(self.resource))
            .is_some_and(|asset| asset.resource == TransferResource::Rules)
    }

    /// Stop the transfer; caller clears map progress and fails GO handoff.
    pub(crate) fn fail(&mut self) {
        self.flow = Flow::Failed;
        self.pending_job = None;
        self.deadline = None;
        self.worker = None;
        self.host_bytes.clear();
        self.peers.clear();
    }

    fn queue_job(&mut self, asset: Asset, action: JobAction) -> Result<()> {
        if self.worker.is_none() {
            self.worker = Some(Worker::new()?);
        }
        self.pending_job = Some(Job {
            generation: self.generation,
            asset,
            action,
        });
        Ok(())
    }

    /// Advance one synchronous state transition (deadline check, worker
    /// completions, in-memory rules install, resource inspection). Call in a
    /// loop while it returns `Ok(Some(action))`, then call [`Self::flush_worker_job`]
    /// and [`Self::poll_network`].
    pub(crate) fn step_state(
        &mut self,
        session: &mut MatchSession,
        process_assets: &mut ProcessAssets,
    ) -> Result<Option<MapPumpAction>> {
        ensure!(
            self.deadline
                .is_none_or(|deadline| Instant::now() <= deadline),
            "LAN map transfer timed out"
        );
        loop {
            let Some(worker) = self.worker.as_ref() else {
                break;
            };
            match worker.responses.try_recv() {
                Ok(completion) => {
                    if let Some(action) = self.handle_completion(completion)? {
                        return Ok(Some(action));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("LAN asset worker stopped"),
            }
        }
        if let Flow::InstallRules(bytes) = &mut self.flow {
            let taken = std::mem::take(bytes);
            self.flow = Flow::AwaitingDriver;
            let manifest = session
                .room_inis()
                .cloned()
                .ok_or_else(|| anyhow!("the room rules changed"))?;
            session.accept_room_inis(std::sync::Arc::new(
                crate::rules::room_inis::RoomIniPack {
                    manifest,
                    bytes: taken.into(),
                },
            ))?;
            process_assets.sync_room_inis(session.room_ini_inputs())?;
            return Ok(self.advance_after_resource());
        }
        if matches!(self.flow, Flow::Inspect) {
            let key = self.key.as_ref().expect("selected LAN asset");
            let asset = key.assets[self.resource].clone();
            let host = key.host;
            if asset.resource == TransferResource::Rules {
                if session.verified_room_inis().is_none()
                    && let Ok(local) = process_assets.local_room_pack(session.room_ini_inputs())
                    && session.room_inis() == Some(&local.manifest)
                {
                    session.accept_room_inis(local)?;
                }
                if let Some(pack) = session.verified_room_inis() {
                    if host {
                        self.host_bytes
                            .push((TransferResource::Rules, pack.bytes.to_vec()));
                    }
                    process_assets.sync_room_inis(session.room_ini_inputs())?;
                    return Ok(self.advance_after_resource());
                }
                ensure!(!host, "the host's room rules changed");
                self.flow = Flow::Download(Download::new(asset));
                return Ok(Some(MapPumpAction::RoomNotice("VERA:SyncingHostInis")));
            }
            self.flow = Flow::AwaitingDriver;
            return Ok(Some(MapPumpAction::NeedLocalSource {
                resource: asset.resource,
            }));
        }
        Ok(None)
    }

    fn handle_completion(&mut self, completion: Completion) -> Result<Option<MapPumpAction>> {
        if completion.generation != self.generation || self.key.is_none() {
            return Ok(None);
        }
        let resource = completion.resource;
        let value = completion
            .result
            .map_err(|()| anyhow!("LAN asset read or validation failed"))?;
        match (&self.flow, value) {
            (Flow::AwaitRead(expected), IoValue::Bytes(bytes)) if *expected == resource => {
                if resource == TransferResource::Preview {
                    self.flow = Flow::AwaitingDriver;
                    return Ok(Some(MapPumpAction::NeedHostPreview { bytes }));
                }
                self.host_bytes.push((resource, bytes));
                Ok(self.advance_after_resource())
            }
            (Flow::AwaitCache(expected), IoValue::Cached(Some(loaded)))
                if *expected == resource =>
            {
                self.flow = Flow::AwaitingDriver;
                let generated = self.key.as_ref().and_then(|key| key.generated.clone());
                Ok(Some(MapPumpAction::AcceptTransferAsset {
                    loaded,
                    resource,
                    generated,
                }))
            }
            (Flow::AwaitCache(expected), IoValue::Cached(None)) if *expected == resource => {
                let asset = self
                    .key
                    .as_ref()
                    .expect("selected LAN asset")
                    .asset(resource)
                    .expect("selected resource")
                    .clone();
                self.flow = Flow::Download(Download::new(asset));
                Ok(None)
            }
            (Flow::AwaitInstall(expected), IoValue::Installed(loaded)) if *expected == resource => {
                self.flow = Flow::AwaitingDriver;
                let generated = self.key.as_ref().and_then(|key| key.generated.clone());
                Ok(Some(MapPumpAction::AcceptTransferAsset {
                    loaded,
                    resource,
                    generated,
                }))
            }
            _ => anyhow::bail!("LAN asset completion differs from current work"),
        }
    }

    /// Answer [`MapPumpAction::NeedLocalSource`].
    pub(crate) fn provide_local_source(
        &mut self,
        settings_dir: Option<&Path>,
        session: &mut MatchSession,
        process_assets: &ProcessAssets,
        local: Option<LoadedMapSource>,
    ) -> Result<Option<MapPumpAction>> {
        let key = self.key.as_ref().expect("selected LAN asset");
        let asset = key.assets[self.resource].clone();
        let host = key.host;
        let effective = key.effective.clone();
        if let Some(source) = &local {
            ensure!(
                source.physical_identity() == Some((asset.total, asset.digest.as_str())),
                "local LAN asset changed"
            );
        }
        if asset.resource != TransferResource::Preview
            && let Some(source) = local.clone()
        {
            session.accept_verified_network_map_source(source, effective)?;
            if !host {
                return Ok(self.advance_after_resource());
            }
        }
        if host {
            let assets = process_assets
                .manager()
                .ok_or_else(|| anyhow!("assets missing"))?;
            let source = local.ok_or_else(|| anyhow!("host LAN asset is unavailable"))?;
            let source = crate::map::source::prepare_transfer_map_source(&source, assets)?;
            self.flow = Flow::AwaitRead(asset.resource);
            self.queue_job(asset, JobAction::Read(source))?;
        } else {
            let directory = settings_dir
                .ok_or_else(|| anyhow!("settings directory missing"))?
                .join("NetworkMaps");
            self.flow = Flow::AwaitCache(asset.resource);
            self.queue_job(asset, JobAction::Cached(directory))?;
        }
        Ok(None)
    }

    /// Answer [`MapPumpAction::NeedHostPreview`].
    pub(crate) fn provide_host_preview(
        &mut self,
        session: &mut MatchSession,
        source: Option<LoadedMapSource>,
        bytes: Vec<u8>,
    ) -> Result<Option<MapPumpAction>> {
        let key = self.key.as_ref().expect("selected LAN asset");
        let source = source.ok_or_else(|| anyhow!("generated preview disappeared"))?;
        let asset = key
            .asset(TransferResource::Preview)
            .expect("preview manifest");
        ensure!(
            source.physical_identity() == Some((asset.total, asset.digest.as_str())),
            "generated preview changed"
        );
        let seed_digest = key
            .asset(TransferResource::Seed)
            .expect("selected seed")
            .digest
            .clone();
        session.accept_network_random_map_preview(&seed_digest, source)?;
        self.host_bytes.push((TransferResource::Preview, bytes));
        Ok(self.advance_after_resource())
    }

    /// Advance past the completed current resource, returning either a guest
    /// progress update for the next resource or [`MapPumpAction::Finalize`].
    pub(crate) fn advance_after_resource(&mut self) -> Option<MapPumpAction> {
        self.resource += 1;
        let key = self.key.as_ref().expect("selected LAN asset");
        if self.resource < key.assets.len() {
            self.flow = Flow::Inspect;
            self.deadline = Some(Instant::now() + TRANSFER_TIMEOUT);
            if !key.host {
                return Some(MapPumpAction::Progress(Some((
                    0,
                    key.assets[self.resource].total as u32,
                ))));
            }
            return None;
        }
        self.flow = Flow::Finalizing;
        Some(MapPumpAction::Finalize {
            effective: key.effective.clone(),
        })
    }

    /// Complete [`MapPumpAction::Finalize`] after the driver verified agreement
    /// and installed the map source into the setup dialog.
    pub(crate) fn mark_finalized(&mut self) {
        self.deadline = None;
        let host = self.key.as_ref().is_some_and(|key| key.host);
        self.flow = if host { Flow::Serving } else { Flow::Complete };
    }

    pub(crate) fn flush_worker_job(&mut self) -> Result<()> {
        if let Some(job) = self.pending_job.take() {
            match self
                .worker
                .as_ref()
                .expect("pending job worker")
                .requests
                .try_send(job)
            {
                Ok(()) => {}
                Err(TrySendError::Full(job)) => self.pending_job = Some(job),
                Err(TrySendError::Disconnected(_)) => anyhow::bail!("LAN asset worker stopped"),
            }
        }
        Ok(())
    }

    /// Queue one guest download-window request or up to `MAX_PUMP_PACKETS` host
    /// chunks onto `service`'s setup FIFO.
    pub(crate) fn poll_network(
        &mut self,
        service: &mut super::LanService,
        session: &MatchSession,
    ) -> Result<()> {
        let Some(key) = self.key.as_ref() else {
            return Ok(());
        };
        if let Flow::Download(download) = &mut self.flow
            && !download.requested
        {
            let endpoint = service
                .admitted_host()
                .map(|(_, endpoint)| endpoint)
                .ok_or_else(|| anyhow!("no admitted LAN map host"))?;
            let packet = Packet::encode(
                PacketKind::Request,
                key,
                download.asset.resource,
                download.bytes.len(),
                &[],
            )?;
            if service.queue_setup(std::iter::once((packet, super::direct(endpoint))))? {
                download.requested = true;
            }
        }
        if key.host {
            self.pump_host(service, session)?;
        }
        Ok(())
    }

    fn pump_host(&mut self, service: &mut super::LanService, session: &MatchSession) -> Result<()> {
        self.peers
            .retain(|peer| session.network_endpoint_source(peer.endpoint).is_some());
        if self.peers.is_empty() {
            return Ok(());
        }
        for _ in 0..MAX_PUMP_PACKETS {
            if service.pending_setup_len() >= MAX_QUEUED_ASSET_PACKETS {
                break;
            }
            let index = self.next_peer % self.peers.len();
            self.next_peer = (index + 1) % self.peers.len();
            let peer = &mut self.peers[index];
            let Some(window) = &mut peer.window else {
                continue;
            };
            let Some((_, bytes)) = self
                .host_bytes
                .iter()
                .find(|(resource, _)| *resource == window.resource)
            else {
                continue;
            };
            let end = (window.next + CHUNK).min(window.end);
            let packet = Packet::encode(
                PacketKind::Chunk,
                self.key.as_ref().expect("selected LAN map"),
                window.resource,
                window.next,
                &bytes[window.next..end],
            )?;
            if !service.queue_setup(std::iter::once((packet, super::direct(peer.endpoint))))? {
                break;
            }
            window.next = end;
            if end == window.end {
                peer.next_offsets[resource_index(window.resource)] = end;
                peer.window = None;
            }
        }
        Ok(())
    }

    /// Decode and apply one `VLMP` packet. Returns `Ok(Some((done, total)))`
    /// when a guest received a chunk and the UI progress bar should update.
    pub(crate) fn receive_packet(
        &mut self,
        settings_dir: Option<&Path>,
        current_scope: Option<SessionScope>,
        admitted_host: Option<SocketAddrV4>,
        session: &MatchSession,
        source: SocketAddrV4,
        bytes: &[u8],
    ) -> Result<Option<(u32, u32)>> {
        let packet = Packet::decode(bytes)?;
        if current_scope != Some(packet.scope) {
            return Ok(None);
        }
        let Some(key) = &self.key else {
            return Ok(None);
        };
        if !packet.matches_key(key) {
            return Ok(None);
        }
        let Some(asset) = key.asset(packet.resource) else {
            return Ok(None);
        };
        if key.host {
            ensure!(
                matches!(packet.kind, PacketKind::Request),
                "guest supplied LAN map bytes"
            );
            let admitted = session
                .network_endpoint_source(source)
                .ok_or_else(|| anyhow!("LAN asset request is not admitted"))?;
            ensure!(
                session
                    .network_setup()
                    .is_some_and(|setup| admitted != setup.local_player_index),
                "local source requested LAN bytes"
            );
            ensure!(
                packet.offset < asset.total && packet.offset % WINDOW_BYTES == 0,
                "LAN asset request offset is not canonical"
            );
            let peer =
                if let Some(index) = self.peers.iter().position(|peer| peer.endpoint == source) {
                    &mut self.peers[index]
                } else {
                    ensure!(
                        self.peers.len() < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT - 1,
                        "too many LAN asset peers"
                    );
                    self.peers.push(Peer {
                        endpoint: source,
                        next_offsets: [0; 4],
                        window: None,
                    });
                    self.peers.last_mut().expect("new LAN asset peer")
                };
            if let Some(window) = &peer.window {
                ensure!(
                    window.resource == packet.resource && window.base == packet.offset,
                    "LAN asset peer changed its outstanding window"
                );
                return Ok(None);
            }
            if packet.offset < peer.next_offsets[resource_index(packet.resource)] {
                return Ok(None);
            }
            ensure!(
                packet.offset == peer.next_offsets[resource_index(packet.resource)],
                "LAN asset peer skipped a window"
            );
            peer.window = Some(SendWindow {
                resource: packet.resource,
                base: packet.offset,
                next: packet.offset,
                end: (packet.offset + WINDOW_BYTES).min(asset.total),
            });
            return Ok(None);
        }
        ensure!(
            admitted_host == Some(source),
            "LAN asset chunk is not from the admitted host"
        );
        ensure!(
            matches!(packet.kind, PacketKind::Chunk),
            "host requested guest map bytes"
        );
        let Flow::Download(download) = &mut self.flow else {
            return Ok(None);
        };
        if download.asset.resource != packet.resource {
            return Ok(None);
        }
        let complete = download.receive(packet.offset, packet.bytes)?;
        let progress = (download.completed_bytes() as u32, download.asset.total as u32);
        if complete {
            let Flow::Download(download) =
                std::mem::replace(&mut self.flow, Flow::AwaitInstall(packet.resource))
            else {
                unreachable!("download just completed");
            };
            if download.asset.resource == TransferResource::Rules {
                self.flow = Flow::InstallRules(download.bytes);
            } else {
                let directory = settings_dir
                    .ok_or_else(|| anyhow!("settings directory missing"))?
                    .join("NetworkMaps");
                self.queue_job(
                    download.asset,
                    JobAction::Install(directory, download.bytes),
                )?;
            }
        }
        Ok(Some(progress))
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::net::global::{GlobalDestination, GlobalMessage};
    use crate::net::reliable::{Delivery, LanConnectionConfig, LanConnections, RetryTiming};
    use crate::net::udp::{LanUdpTransport, UdpBindConfig};
    use std::net::Ipv4Addr;

    fn key(resource: TransferResource, bytes: &[u8]) -> Key {
        let mut identity = crate::util::sha256::Sha256::new();
        identity.update(bytes);
        Key {
            scope: SessionScope {
                epoch: [3; 16],
                revision: 7,
            },
            identity: identity.finalize(),
            host: false,
            effective: String::new(),
            generated: None,
            assets: vec![Asset {
                resource,
                digest: crate::util::sha256::sha256_hex(bytes),
                total: bytes.len(),
            }],
        }
    }
    fn transport() -> LanUdpTransport {
        let endpoint = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        LanUdpTransport::bind(
            UdpBindConfig {
                primary: endpoint,
                alternate: endpoint,
            },
            LanConnections::new(
                LanConnectionConfig::default(),
                RetryTiming {
                    retry_delta: 10,
                    max_retries: 100,
                    timeout: 1000,
                },
            ),
        )
        .unwrap()
    }
    fn service_udp(sender: &mut LanUdpTransport, receiver: &mut LanUdpTransport, now: &mut u32) {
        *now = now.wrapping_add(1);
        sender.service(*now);
        receiver.service(*now);
    }
    fn receive(
        sender: &mut LanUdpTransport,
        receiver: &mut LanUdpTransport,
        now: &mut u32,
    ) -> GlobalMessage {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            service_udp(sender, receiver, now);
            if let Some(message) = receiver.pop_global_received() {
                return message;
            }
            assert!(
                Instant::now() < deadline,
                "LAN asset datagram did not arrive"
            );
        }
    }

    // Send full, reversed windows over the same sockets and packet codec used in a room.
    fn transfer_over_udp(resource: TransferResource, bytes: &[u8]) -> Vec<u8> {
        let key = key(resource, bytes);
        let mut download = Download::new(key.assets[0].clone());
        let (mut host, mut guest) = (transport(), transport());
        let mut now = 0;
        let (host_address, guest_address) =
            (host.primary_addr().unwrap(), guest.primary_addr().unwrap());
        while download.bytes.len() < bytes.len() {
            let offset = download.bytes.len();
            let request = Packet::encode(PacketKind::Request, &key, resource, offset, &[]).unwrap();
            assert!(guest.global_mut().send(
                &request,
                GlobalDestination::direct(host_address),
                Delivery::Reliable,
                0
            ));
            download.requested = true;
            let received = receive(&mut guest, &mut host, &mut now);
            let request = Packet::decode(&received.payload).unwrap();
            assert!(request.matches_key(&key));
            assert_eq!(request.offset, offset);
            assert_eq!(request.resource, resource);
            let end = (offset + WINDOW_BYTES).min(bytes.len());
            let offsets: Vec<_> = (offset..end).step_by(CHUNK).collect();
            for &start in offsets.iter().rev() {
                let finish = (start + CHUNK).min(end);
                let chunk = Packet::encode(
                    PacketKind::Chunk,
                    &key,
                    resource,
                    start,
                    &bytes[start..finish],
                )
                .unwrap();
                assert!(host.global_mut().send(
                    &chunk,
                    GlobalDestination::direct(guest_address),
                    Delivery::Reliable,
                    0
                ));
            }
            for _ in offsets {
                let received = receive(&mut host, &mut guest, &mut now);
                let chunk = Packet::decode(&received.payload).unwrap();
                assert!(chunk.matches_key(&key));
                assert_eq!(chunk.resource, resource);
                download.receive(chunk.offset, chunk.bytes).unwrap();
            }
        }
        assert_eq!(download.bytes, bytes);
        let deadline = Instant::now() + Duration::from_secs(2);
        while host.global().queued_send_count() != 0 || guest.global().queued_send_count() != 0 {
            service_udp(&mut host, &mut guest, &mut now);
            assert!(Instant::now() < deadline, "LAN asset ACKs did not drain");
        }
        download.bytes
    }

    #[test]
    fn host_inis_survive_reordered_lan_windows_and_verify_in_memory() {
        let bytes = b"[General]\nGravity=9\n".repeat(WINDOW_BYTES / 9);
        let received = transfer_over_udp(TransferResource::Rules, &bytes);
        let manifest = crate::rules::room_inis::RoomIniManifest {
            source_sha256: crate::util::sha256::sha256_hex(&bytes),
            byte_length: bytes.len(),
        };
        manifest.verify(&received).unwrap();
    }

    #[test]
    fn udp_reordered_asset_windows_install_the_exact_generated_seed() {
        let mut options = crate::map::rmg::RmgOptions::default();
        options.seed = 1234;
        options.normalize();
        let mut bytes = options.to_sed_bytes(false);
        bytes.extend_from_slice(b"\n;");
        bytes.extend(std::iter::repeat_n(b'x', WINDOW_BYTES));
        let received = transfer_over_udp(TransferResource::Seed, &bytes);
        let digest = crate::util::sha256::sha256_hex(&bytes);
        let directory = crate::map::source::test_support::TestDirectory::new("lan-udp-seed");
        let loaded = crate::map::source::install_received_asset(
            directory.path(),
            received,
            &digest,
            bytes.len(),
            TransferResource::Seed,
        )
        .unwrap();
        assert_eq!(
            loaded.source.physical_identity(),
            Some((bytes.len(), digest.as_str()))
        );
        let crate::map::source::TransferContent::Scenario(ini) = loaded.content else {
            panic!("received seed INI");
        };
        let mut decoded = crate::map::rmg::RmgOptions::default();
        decoded.apply_sed(&ini, false);
        decoded.normalize();
        assert_eq!(decoded, options);
    }

    #[test]
    fn asset_window_rejects_changed_duplicate_size_and_previous_options_scope() {
        let bytes = vec![5; CHUNK + 2];
        let key = key(TransferResource::Map, &bytes);
        let encoded = Packet::encode(
            PacketKind::Chunk,
            &key,
            TransferResource::Map,
            0,
            &bytes[..CHUNK],
        )
        .unwrap();
        let mut old_scope = encoded.clone();
        old_scope[21..29].copy_from_slice(&(key.scope.revision - 1).to_le_bytes());
        assert!(!Packet::decode(&old_scope).unwrap().matches_key(&key));
        let mut download = Download::new(key.assets[0].clone());
        download.requested = true;
        assert!(!download.receive(0, &bytes[..CHUNK]).unwrap());
        assert!(!download.receive(0, &bytes[..CHUNK]).unwrap());
        assert!(download.receive(0, &vec![6; CHUNK]).is_err());
        assert!(download.receive(CHUNK, &[5]).is_err());
        assert!(download.receive(WINDOW_BYTES, &[5]).is_err());
        assert!(
            download.bytes.is_empty(),
            "incomplete window published partial bytes"
        );
        assert!(download.receive(CHUNK, &[5, 5]).unwrap());
        assert_eq!(download.bytes, bytes);
        let mut malformed = encoded;
        for unknown in [4, u8::MAX] {
            malformed[61] = unknown;
            assert!(Packet::decode(&malformed).is_err());
        }
    }
}
