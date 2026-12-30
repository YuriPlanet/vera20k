//! The LAN visit's physical service (`Layer::Services`). Discovery records are
//! projections; accepted participant addresses belong to `MatchSession`. One
//! socket pair moves from this service to `LiveCommandSession` at the native
//! 697B70 connection boundary.
//!
//! Retail LAN opens IPX at 52E3D2..52E41F. This owner's IPv4 broadcast is an
//! explicit VERA transport adaptation; application messages remain the native
//! 455-byte protocol from 5DF9E0/5DFE00/5E00B0.
//!
//! Frame-loop polling, shell-page dispatch, and UI-coupled orchestration live
//! in `crate::app::lan_service_driver` (`Layer::Entry`).

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::app::match_protocol::network_setup::NetworkSetupRequest;
use crate::app::match_runtime::network_quality::{NetworkQualityReport, NetworkQualityStats};
use crate::app::match_runtime::session::{MatchSession, SessionMode, WallBucketTimer};
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::process_assets::ProcessAssets;
use crate::app::shell_network_setup::agreement::MultiplayerAgreement;
use crate::net::global::{GlobalDestination, GlobalMessage};
use crate::net::lan_messages::{
    LanCompatibility, LanJoinRequest, LanMessage, LanMessageKind, LanNamedMessage, LanPayload,
    LanSessionProof, SessionScope,
};
use crate::net::live_commands::LiveCommandSession;
use crate::net::reliable::{
    Delivery, LAN_PRODUCT_ID, LanConnectionConfig, LanConnections, RetryTiming,
};
use crate::net::udp::{DEFAULT_LAN_PORT, LanUdpTransport, UdpBindConfig};
use crate::ui::lan_shell::{LanGameRow, LanPlayerRow, LanSelectionChange};

// VERA IPv4 setup lease: 1800 native 16-ms wall buckets (28.8s), allowing
// more than 21 missed 83-bucket announcements. Native 5DF9E0 owns the same
// presence cadence; 5E1410's native Type5 probe is not an admitted-peer lease.
const SETUP_PEER_LEASE: u32 = 1800;

/// What one setup keepalive did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupKeepalive {
    /// Not a renewal: another scope or sender, or a replayed sequence.
    Ignored,
    /// Renewed its sender's setup lease.
    Renewed,
    /// VERA: a direct spawn's participant, named here, runs another build.
    OtherBuild(String),
    /// VERA: a direct spawn's participant, named here, plays other rules.
    OtherRules(String),
}

const LOBBY_RETRY_TIMING: RetryTiming = RetryTiming {
    retry_delta: 30,
    max_retries: u32::MAX,
    timeout: 600,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepartureReason {
    Kicked,
    Back,
    CancelJoin { game_id: u64 },
}

struct DepartureWait {
    reason: DepartureReason,
    deadline: WallBucketTimer,
    receipt: bool,
    completed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeerAdmission {
    pub join_nonce: [u8; 16],
    pub admission_nonce: [u8; 16],
}

/// Derived from the host's admitted Session snapshot. This names which
/// challenge may assemble a peer's Type3 into the local Session; it is not a
/// second participant/address writer.
struct PeerAdmissionRecord {
    name: String,
    identity: PeerAdmission,
    lease: Option<WallBucketTimer>,
    heartbeat_sequence: Option<u32>,
}

impl PeerAdmissionRecord {
    fn project(previous: Option<Self>, name: String, identity: PeerAdmission) -> Self {
        if let Some(previous) = previous
            && previous.name.eq_ignore_ascii_case(&name)
            && previous.identity == identity
        {
            return previous;
        }
        Self {
            name,
            identity,
            lease: None,
            heartbeat_sequence: None,
        }
    }
}

#[derive(Clone)]
struct PendingAdmission {
    endpoint: SocketAddr,
    request: LanMessage,
    /// `request`'s join fields, read when it arrived.
    fields: LanJoinRequest,
    identity: PeerAdmission,
    deadline: WallBucketTimer,
}

#[derive(Debug, Clone)]
struct DiscoveryRecord {
    endpoint: SocketAddr,
    name: String,
    open: bool,
    last_seen: u32,
}

#[derive(Debug, Clone)]
struct ObservedParticipant {
    endpoint: SocketAddr,
    message: LanMessage,
    last_seen: u32,
}

/// VERA: an outside-data clamp. gamemd's receive adds each new name to its
/// growable game list (`0x005E038F`); here a new sender is ignored while the
/// list is full, listed rows keep refreshing, and the `0x005DB720` expiry frees
/// rows. It bounds what each advertisement re-projects and compares.
const MAX_LAN_GAMES: usize = 64;

/// VERA: the same clamp for lobby player observations. A row is kept per sender
/// and message kind, so a player sending both Presence and ParticipantDetails
/// takes two.
const MAX_LAN_PARTICIPANTS: usize = 256;

/// VERA: rows one IPv4 address may hold in each table, so one machine sending
/// from many ports cannot fill a table. A game binds the one LAN port, so an
/// honest address holds one game and two observations; the rest is room for
/// machines behind one address.
const MAX_LAN_GAMES_PER_ADDRESS: usize = 4;
const MAX_LAN_PARTICIPANTS_PER_ADDRESS: usize = 8;

/// How long a player the host kicks from VERA's room is kept out of it.
const KICK_KEEP_OUT_BUCKETS: u32 =
    crate::app::match_runtime::frame_pacer::frame_bucket(5 * 60 * 1000);

/// A player the host kicked from VERA's room: joins from that address or
/// name are refused until the wall bucket `until`.
struct KeptOut {
    address: SocketAddr,
    name: String,
    until: u32,
}

/// Why [`open_service`] could not open the LAN sockets.
#[derive(Debug)]
pub enum LanOpenError {
    /// A previous online match's relay departure is still draining.
    WaitingForOnlineDeparture,
    /// Binding or starting the UDP transport failed.
    Io(std::io::Error),
}

/// One derived observation for the existing GO admission owner. No retained state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupTransportObservation {
    pub queued: usize,
    pub response_time: u32,
    pub service_ok: bool,
}

pub struct LanService {
    build_version: String,
    setup_generation: u64,
    setup_scope: Option<SessionScope>,
    automation_consent: automation::Consent,
    setup_agreement: Option<MultiplayerAgreement>,
    received_options: Option<options::ReceivedOptions>,
    join_nonce: Option<[u8; 16]>,
    admission_nonce: Option<[u8; 16]>,
    // Correlation only. MatchSession remains the sole admitted roster/address owner.
    pending_admissions: Vec<PendingAdmission>,
    peer_admissions: BTreeMap<SocketAddr, PeerAdmissionRecord>,
    setup_reassembly: crate::net::lan_messages::extended_setup::Reassembly,
    maps: maps::Transfers,
    pending_setup: VecDeque<(Vec<u8>, GlobalDestination)>,
    // The loading ACK drain's deadline (loading.rs). The browser keeps it
    // across event-loop turns; the desktop loader waits it out in one milestone.
    loading_drain: Option<crate::sim::timer::CdTimer>,
    transport: Option<LanUdpTransport>,
    // Explicit visit exit, never inferred from silence or the current screen.
    // The same socket owner survives until its terminal relay ACK arrives.
    online_closing: bool,
    online_timing: Option<crate::net::lockstep::WolStartTiming>,
    // This process replaces one that left the match: the others are already
    // playing, and its loading is nobody's business but its own.
    online_restore: bool,
    // A player gave the online start up before this game's loading screen was
    // there to end. The load takes it first.
    early_departure: Option<GlobalMessage>,
    games: Vec<DiscoveryRecord>,
    /// Radio observations for BB only; never admitted as gameplay endpoints.
    observed_participants: Vec<ObservedParticipant>,
    selected_game: Option<u64>,
    pending_host: Option<SocketAddr>,
    admitted_host: Option<(String, SocketAddr)>,
    departure: Option<DepartureWait>,
    /// Native5DF9E0's independent discovery/query/presence timers.
    discovery_timer: WallBucketTimer,
    query_timer: WallBucketTimer,
    presence_timer: WallBucketTimer,
    force_presence: bool,
    force_query: bool,
    deferred_setup: VecDeque<NetworkSetupRequest>,
    /// Optional share address published by an active `[NetTransport]` mod
    /// (overrides the probed local LAN IP when present).
    transport_share_address: Option<String>,
    /// Ordered Multi-Mod folder list active on this process (published in host
    /// `ExtendedOptions` so guests can detect mod-order mismatches directly).
    local_mod_order: Vec<String>,
    /// Last mod-order mismatch notice surfaced in room chat (deduplicates revisions).
    last_mod_mismatch_announced: Option<String>,
    /// Active pluggable Wasm `[NetTransport]` worker and channel bridge.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    net_transport: Option<NetTransportRuntime>,
    /// Declared `[NetTransport]` metadata remembered even if loading failed,
    /// so Copy Address never falls back to exposing the host's local LAN IP.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    declared_transport: Option<crate::assets::mod_definition::NetTransportDecl>,
    /// Sanitized load error when a declared `[NetTransport]` failed to start.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    transport_load_error: Option<String>,
    /// VERA-only: who the host kicked and may not rejoin yet.
    kept_out: Vec<KeptOut>,
    /// A direct spawn launch (docs/en/spawn.md): the launcher admitted the
    /// roster and the map, so discovery, join/confirm and map transfer never
    /// run; scope, nonces and endpoints come from [`DirectAdmission`].
    preadmitted: bool,
}

impl LanService {
    pub fn open(build_version: String) -> std::io::Result<Self> {
        // Discovery shares its transport with lobby chat. Use exactly one
        // destination so a peer accepting both broadcast forms sees one copy.
        #[cfg(target_os = "horizon")]
        let broadcast = Self::horizon_subnet_broadcast().unwrap_or(Ipv4Addr::BROADCAST);
        #[cfg(not(target_os = "horizon"))]
        let broadcast = Ipv4Addr::BROADCAST;
        Self::open_on(
            UdpBindConfig::default(),
            &[SocketAddr::from((broadcast, DEFAULT_LAN_PORT))],
            build_version,
        )
    }

    #[cfg(target_os = "horizon")]
    fn horizon_subnet_broadcast() -> Option<Ipv4Addr> {
        unsafe extern "C" {
            fn platform_network_profile(
                ip: *mut u8,
                mask: *mut u8,
                gateway: *mut u8,
                size: usize,
            ) -> bool;
        }
        let mut ip = [0u8; 16];
        let mut mask = [0u8; 16];
        let mut gateway = [0u8; 16];
        // SAFETY: All three buffers are 16 bytes long and writable for `size`.
        let ok = unsafe {
            platform_network_profile(
                ip.as_mut_ptr(),
                mask.as_mut_ptr(),
                gateway.as_mut_ptr(),
                ip.len(),
            )
        };
        if !ok {
            return None;
        }
        subnet_broadcast_from_c_quads(&ip, &mask)
    }

    /// The same physical service with explicit interfaces for two independent
    /// diagnostic clients. This changes socket routing only, never admission,
    /// protocol timing, queues or gameplay state.
    pub fn open_on(
        bind: UdpBindConfig,
        discovery_targets: &[SocketAddr],
        build_version: String,
    ) -> std::io::Result<Self> {
        let mut transport = LanUdpTransport::bind(
            bind,
            LanConnections::new(LanConnectionConfig::default(), LOBBY_RETRY_TIMING),
        )?;
        transport.set_broadcast_targets(discovery_targets)?;
        Ok(Self::with_transport(transport, build_version))
    }

    /// Normal App activation; explicit/manual-clock fixture constructors stay synchronous.
    pub fn start_io_pump(&mut self) -> std::io::Result<()> {
        self.transport
            .as_mut()
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    "LAN transport is not installed",
                )
            })?
            .start_io_pump(crate::app::match_runtime::frame_pacer::wall_clock_bucket)
    }

    fn with_transport(transport: LanUdpTransport, build_version: String) -> Self {
        Self {
            build_version,
            transport: Some(transport),
            online_closing: false,
            online_timing: None,
            online_restore: false,
            early_departure: None,
            games: Vec::new(),
            observed_participants: Vec::new(),
            selected_game: None,
            pending_host: None,
            admitted_host: None,
            departure: None,
            discovery_timer: Default::default(),
            query_timer: Default::default(),
            presence_timer: Default::default(),
            force_presence: true,
            force_query: false,
            deferred_setup: Default::default(),
            transport_share_address: None,
            local_mod_order: Vec::new(),
            last_mod_mismatch_announced: None,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            net_transport: None,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            declared_transport: None,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            transport_load_error: None,
            kept_out: Vec::new(),
            preadmitted: false,
            setup_generation: 0,
            setup_scope: None,
            automation_consent: Default::default(),
            setup_agreement: None,
            received_options: None,
            join_nonce: None,
            admission_nonce: None,
            pending_admissions: Vec::new(),
            peer_admissions: Default::default(),
            setup_reassembly: Default::default(),
            maps: Default::default(),
            pending_setup: Default::default(),
            loading_drain: None,
        }
    }

    pub fn build_version(&self) -> &str {
        &self.build_version
    }

    pub fn has_transport(&self) -> bool {
        self.transport.is_some()
    }

    /// Address shared by the LAN host's **Copy Address** button. Never shown
    /// onscreen. When a `[NetTransport]` mod is active, returns only its share
    /// address (never falling back to the local LAN IP).
    pub fn lan_share_address(&self) -> Option<String> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if self.has_net_transport() {
            return self.net_transport.as_ref().and_then(|rt| {
                rt.handle
                    .share_address()
                    .or_else(|| self.transport_share_address.clone())
            });
        }
        if let Some(addr) = &self.transport_share_address {
            return Some(addr.clone());
        }
        let port = self.transport.as_ref()?.primary_port()?;
        let ip = probe_local_ip();
        Some(format_share_address(ip, port))
    }

    /// Stream-safe human-readable status message when a `[NetTransport]` mod is
    /// active and not yet ready (never contains the share address).
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn transport_status_message(&self) -> Option<String> {
        if let Some(rt) = self.net_transport.as_ref() {
            return match rt.handle.status() {
                vera20k_wasm_net::NetTransportStatus::Ready { .. } => None,
                vera20k_wasm_net::NetTransportStatus::Error(err) => Some(format!(
                    "{} error: {}",
                    rt.decl.name,
                    sanitize_transport_status(&err)
                )),
                vera20k_wasm_net::NetTransportStatus::Idle
                | vera20k_wasm_net::NetTransportStatus::Bootstrapping => {
                    Some(format!("Preparing {} address...", rt.decl.name))
                }
            };
        }
        let decl = self.declared_transport.as_ref()?;
        let err = self
            .transport_load_error
            .as_deref()
            .unwrap_or("transport failed to load");
        Some(format!(
            "{} error: {}",
            decl.name,
            sanitize_transport_status(err)
        ))
    }

    /// Records a declared `[NetTransport]` whose module failed to load so
    /// stream-safe Copy Address never falls back to the local LAN IP.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn note_transport_load_error(
        &mut self,
        decl: crate::assets::mod_definition::NetTransportDecl,
        error: String,
    ) {
        self.declared_transport = Some(decl);
        self.transport_load_error = Some(sanitize_transport_status(&error));
    }

    /// Sets or clears the active `[NetTransport]` mod's share address.
    pub fn set_transport_share_address(&mut self, address: Option<String>) {
        self.transport_share_address = address;
    }

    /// Attach a mod-supplied `[NetTransport]` `.wasm` module and wire its
    /// `10.200.0.0/16` virtual bridge directly into the LAN UDP transport.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn attach_net_transport(
        &mut self,
        decl: crate::assets::mod_definition::NetTransportDecl,
        wasm_bytes: Vec<u8>,
    ) -> Result<(), String> {
        use std::sync::Arc;

        let handle = vera20k_wasm_net::NetTransportHandle::spawn(
            wasm_bytes,
            vera20k_wasm_net::policy::NetPolicy::default(),
        )?;
        let bridge: Arc<dyn crate::net::udp::VirtualTransportIo> =
            Arc::new(WasmNetTransportBridge(handle.io()));
        if let Some(transport) = self.transport.as_mut() {
            transport.attach_virtual_bridge(bridge);
        }
        self.declared_transport = Some(decl.clone());
        self.transport_load_error = None;
        self.net_transport = Some(NetTransportRuntime {
            decl,
            handle,
            ready_announced: false,
            last_error_announced: None,
            pending_notices: VecDeque::new(),
        });
        Ok(())
    }

    pub fn set_local_mod_order(&mut self, order: Vec<String>) {
        self.local_mod_order = order;
    }

    pub fn local_mod_order(&self) -> &[String] {
        &self.local_mod_order
    }

    pub fn remember_mod_mismatch_notice(&mut self, notice: &str) -> bool {
        if self.last_mod_mismatch_announced.as_deref() == Some(notice) {
            return false;
        }
        self.last_mod_mismatch_announced = Some(notice.to_owned());
        true
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn has_net_transport(&self) -> bool {
        self.net_transport.is_some() || self.declared_transport.is_some()
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn net_transport_decl(&self) -> Option<&crate::assets::mod_definition::NetTransportDecl> {
        self.net_transport
            .as_ref()
            .map(|rt| &rt.decl)
            .or(self.declared_transport.as_ref())
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn start_transport_host(&mut self) -> Result<(), String> {
        let port = self
            .transport
            .as_ref()
            .and_then(|t| t.primary_port())
            .unwrap_or(DEFAULT_LAN_PORT);
        let alt = crate::net::udp::DEFAULT_ALTERNATE_PORT;
        let Some(rt) = self.net_transport.as_mut() else {
            return Ok(());
        };
        self.transport_share_address = None;
        rt.ready_announced = false;
        rt.last_error_announced = None;
        rt.pending_notices.clear();
        log::info!(
            "Starting NetTransport '{}' host ({port}/{alt})",
            rt.decl.name
        );
        rt.handle.start_host(port, alt)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn take_transport_notice(&mut self) -> Option<String> {
        self.net_transport
            .as_mut()
            .and_then(|rt| rt.pending_notices.pop_front())
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn connect_transport(
        &self,
        address: String,
    ) -> Result<std::sync::mpsc::Receiver<Result<Ipv4Addr, String>>, String> {
        let rt = self
            .net_transport
            .as_ref()
            .ok_or_else(|| "no network transport mod is active".to_owned())?;
        rt.handle.connect(address)
    }

    /// Poll `[NetTransport]` lifecycle status to cache the share address and
    /// queue stream-safe ready/error room notices. Datagrams flow directly
    /// between `UdpIo` and `NetTransportIo` with no main-thread pumping.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn poll_transport_status(&mut self) {
        let Some(rt) = self.net_transport.as_mut() else {
            return;
        };
        if let Some(addr) = rt.handle.share_address() {
            self.transport_share_address = Some(addr);
            if !rt.ready_announced {
                rt.ready_announced = true;
                rt.pending_notices.push_back(format!(
                    "{} is ready. Click Copy Address to copy the invite.",
                    rt.decl.name
                ));
            }
        } else if let vera20k_wasm_net::NetTransportStatus::Error(err) = rt.handle.status() {
            let safe = sanitize_transport_status(&err);
            if rt.last_error_announced.as_deref() != Some(safe.as_str()) {
                rt.last_error_announced = Some(safe.clone());
                rt.pending_notices
                    .push_back(format!("{} error: {safe}", rt.decl.name));
            }
        }
    }

    pub fn pop_global_received(&mut self) -> Option<GlobalMessage> {
        self.transport.as_mut()?.pop_global_received()
    }

    /// The next message of an online match for a game that is `loading` it or
    /// not there yet. A start can be given up while this game's room page
    /// still slides out: that departure waits here for the load it ends.
    pub fn pop_online_received(&mut self, loading: bool) -> Option<GlobalMessage> {
        if loading && let Some(departure) = self.early_departure.take() {
            return Some(departure);
        }
        let incoming = self.pop_global_received()?;
        if !loading && is_departure(&incoming.payload) {
            self.early_departure.get_or_insert_with(|| incoming.clone());
        }
        Some(incoming)
    }

    fn send(&mut self, payload: &[u8], destination: GlobalDestination, reliable: bool) -> bool {
        self.transport.as_mut().is_some_and(|transport| {
            transport.global_mut().send(
                payload,
                destination,
                if reliable {
                    Delivery::Reliable
                } else {
                    Delivery::Unreliable
                },
                0,
            )
        })
    }

    /// All setup control packets share the fragment FIFO. A full native
    /// global channel is backpressure, never successful application admission.
    pub fn queue_setup(
        &mut self,
        packets: impl ExactSizeIterator<Item = (Vec<u8>, GlobalDestination)>,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(packets.len() <= 4096, "LAN setup batch is too large");
        if self.pending_setup.len().saturating_add(packets.len()) > 4096 {
            return Ok(false);
        }
        self.pending_setup.extend(packets);
        self.flush_setup();
        Ok(true)
    }

    pub fn setup_scope(&self) -> Option<SessionScope> {
        self.setup_scope
    }

    pub fn setup_agreement(&self) -> Option<&MultiplayerAgreement> {
        self.setup_agreement.as_ref()
    }

    pub fn set_setup_agreement(&mut self, agreement: Option<MultiplayerAgreement>) {
        self.setup_agreement = agreement;
    }

    pub fn received_options_for_current_scope(&self) -> Option<&options::ExtendedOptions> {
        self.received_options
            .as_ref()?
            .for_scope(self.setup_scope?)
    }

    pub fn set_received_options(&mut self, received: options::ReceivedOptions) {
        self.received_options = Some(received);
    }

    /// Physical source, effective map and generated preview/staging are one
    /// admission through the retained transfer owner, for this exact options.
    pub fn setup_maps_verified(&self, campaign_verified: Option<bool>) -> bool {
        // A direct spawn's map is the launcher's file beside spawn.ini; the
        // selected-mode agreement still compares the rules digest at GO.
        self.setup_scope.is_some_and(|scope| {
            self.preadmitted
                || campaign_verified.unwrap_or_else(|| self.maps.current_verified(scope))
        })
    }

    pub fn setup_roster_complete(&self, session: &MatchSession) -> bool {
        let Some(launch) = session.network_setup() else {
            return false;
        };
        if self.preadmitted {
            // Every remote source was bound from the launch file at install.
            return (0..launch.humans.len()).all(|source| {
                source == launch.local_player_index || session.network_endpoint(source).is_some()
            });
        }
        if !session.host()
            && (self.received_options.is_none()
                || self.peer_admissions.len() != launch.humans.len())
        {
            return false;
        }
        launch.humans.iter().enumerate().all(|(source, human)| {
            if source == launch.local_player_index {
                return session.host()
                    || self.peer_admissions.values().any(|record| {
                        record.name.eq_ignore_ascii_case(&human.name)
                            && Some(record.identity.join_nonce) == self.join_nonce
                            && Some(record.identity.admission_nonce) == self.admission_nonce
                    });
            }
            session
                .network_endpoint(source)
                .and_then(|endpoint| self.peer_admissions.get(&endpoint))
                .is_some_and(|record| record.name.eq_ignore_ascii_case(&human.name))
        })
    }

    pub fn ensure_host_scope(&mut self) -> anyhow::Result<SessionScope> {
        if let Some(scope) = self.setup_scope {
            return Ok(scope);
        }
        let scope = SessionScope {
            epoch: fresh_nonce()?,
            revision: 0,
        };
        self.setup_scope = Some(scope);
        Ok(scope)
    }

    pub fn control_proof(&self) -> anyhow::Result<LanSessionProof> {
        Ok(LanSessionProof {
            scope: self
                .setup_scope
                .ok_or_else(|| anyhow::anyhow!("LAN setup has no admitted scope"))?,
            join_nonce: self.join_nonce.unwrap_or([0; 16]),
            admission_nonce: self.admission_nonce.unwrap_or([0; 16]),
            version: self.build_version.clone(),
            rules_digest: String::new(),
        })
    }

    /// A control proof with this game's rules digest, for the messages whose
    /// receiver compares it: GO, its acknowledgements and setup keepalives.
    pub fn agreed_proof(&self) -> anyhow::Result<LanSessionProof> {
        let mut proof = self.control_proof()?;
        if let Some(agreement) = self.setup_agreement.as_ref() {
            proof.rules_digest.clone_from(&agreement.rules_digest);
        }
        Ok(proof)
    }

    pub fn validate_scope(&self, proof: &LanSessionProof) -> bool {
        self.setup_scope == Some(proof.scope) && self.in_room(proof)
    }

    pub fn accepts_join_reply(
        &self,
        source: SocketAddr,
        proof: &LanSessionProof,
    ) -> bool {
        self.departure.is_none() && self.correlates_join_reply(source, proof)
    }

    fn correlates_join_reply(&self, source: SocketAddr, proof: &LanSessionProof) -> bool {
        self.pending_host == Some(source)
            && self.join_nonce == Some(proof.join_nonce)
            && proof.scope.epoch != [0; 16]
    }

    pub fn validate_peer_agreement(&self, proof: &LanSessionProof) -> bool {
        self.validate_scope(proof)
            && self
                .setup_agreement
                .as_ref()
                .is_some_and(|expected| expected.rules_digest == proof.rules_digest)
    }

    /// The proof names this room at any options revision and uses its build.
    pub fn in_room(&self, proof: &LanSessionProof) -> bool {
        self.setup_scope
            .is_some_and(|scope| scope.epoch == proof.scope.epoch)
            && proof.version == self.build_version
    }

    pub fn queued_setup_count(&self) -> usize {
        self.pending_setup.len()
            + self
                .transport
                .as_ref()
                .map_or(0, |transport| transport.global().queued_send_count())
    }

    pub fn pending_setup_len(&self) -> usize {
        self.pending_setup.len()
    }

    pub fn go_transport_observation(
        &self,
        service_ok: bool,
    ) -> Option<SetupTransportObservation> {
        // Guest GO5DD950..97D observes service success and its queue together.
        // A worker may have timed out the last Type13 since the earlier poll;
        // read that pending failure with the frontier before any App callback.
        let observed = self.transport.as_ref()?.global_observation();
        Some(SetupTransportObservation {
            queued: self.pending_setup.len() + observed.queued_sends,
            response_time: observed.response_time,
            service_ok: service_ok && !observed.pending_delivery_failure,
        })
    }

    pub fn can_queue_go(&self, recipients: usize) -> bool {
        self.queued_setup_count() == 0
            && self
                .transport
                .as_ref()
                .is_some_and(|transport| transport.global().available_send_slots() >= recipients)
    }

    /// Global53FCB0 delivers by arrival, so FIFO admission alone cannot order
    /// a large VERA setup before GO. ACK every earlier packet first; its guest
    /// receive entry then precedes GO even when datagrams reorder in transit.
    /// Keep an unadmitted request in deferred_setup, using this same FIFO only
    /// after capacity for its whole recipient set is available.
    pub fn queue_go(
        &mut self,
        message: &LanMessage,
        destinations: &[GlobalDestination],
    ) -> anyhow::Result<bool> {
        if !self.can_queue_go(destinations.len()) {
            return Ok(false);
        }
        let proof = self.agreed_proof()?;
        let message = message.clone().with_session_proof(&proof)?;
        let transport = self
            .transport
            .as_mut()
            .expect("GO preflight retains transport");
        // Setup Back retains its departure until ACK. Only this drained
        // boundary may retire a former prepared route before a new match.
        if transport.lan_scope().is_some_and(|old| old != proof.scope) {
            transport.clear_lan_scope();
        }
        transport.prepare_lan_scope(proof.scope)?;
        let admitted = self.queue_setup(
            destinations
                .iter()
                .map(|destination| (message.as_bytes().to_vec(), *destination)),
        )?;
        assert!(admitted, "reserved GO batch must fit the setup FIFO");
        assert!(
            self.pending_setup.is_empty(),
            "reserved GO slots must admit every recipient"
        );
        Ok(true)
    }

    pub fn flush_setup(&mut self) {
        if let Some(transport) = self.transport.as_mut() {
            Self::flush_setup_queue(&mut self.pending_setup, &mut *transport.global_mut());
        }
    }

    /// The same FIFO remains here when gameplay takes the physical transport.
    /// A bounded LoadingCallback drain may still leave terminal100 outside
    /// global160; both service phases admit it through this one loop.
    fn flush_setup_queue(
        pending: &mut VecDeque<(Vec<u8>, GlobalDestination)>,
        global: &mut crate::net::global::GlobalChannel,
    ) {
        while let Some((bytes, destination)) = pending.front() {
            if !global.send(bytes, *destination, Delivery::Reliable, 0) {
                break;
            }
            pending.pop_front();
        }
    }

    fn game(&self, id: u64) -> Option<&DiscoveryRecord> {
        self.games
            .iter()
            .find(|record| endpoint_id(record.endpoint) == id)
    }

    pub fn game_endpoint(&self, id: u64) -> Option<SocketAddr> {
        self.game(id).map(|record| record.endpoint)
    }

    pub fn game_rows(&self) -> Vec<LanGameRow> {
        self.games
            .iter()
            .map(|record| LanGameRow {
                id: endpoint_id(record.endpoint),
                name: record.name.clone(),
                open: record.open,
            })
            .collect()
    }

    /// Project the observed lobby participants for the selected game (or all
    /// lobby presence rows when no game is selected).
    pub fn project_player_rows(
        &self,
        local_player_row: LanPlayerRow,
    ) -> (Option<u64>, Vec<LanPlayerRow>) {
        let game = self.selected_game.and_then(|id| self.game(id));
        let game_name_hash =
            game.map(|game| crate::net::lan_messages::game_name_hash(&game.name));
        let selected = self.selected_game;
        let mut players = Vec::new();
        if game.is_none() {
            players.push(local_player_row);
        }
        for peer in &self.observed_participants {
            let color = match (game_name_hash, peer.message.payload()) {
                (Some(hash), LanPayload::ParticipantDetails(fields)) => {
                    if fields.game_name_hash != hash {
                        continue;
                    }
                    fields.color
                }
                (None, LanPayload::Presence { color, .. }) => color,
                _ => continue,
            };
            players.push(LanPlayerRow {
                name: peer.message.name(),
                color: u32::try_from(color).ok(),
                side_icon: None,
                host: game.is_some_and(|game| game.endpoint == peer.endpoint),
                accepted: false,
            });
        }
        (selected, players)
    }

    /// Native 5DB720 expires discovery advertisements after 300 wall buckets
    /// and participant observations after 360. Returns `(games_changed,
    /// players_changed)`.
    pub fn expire_discovery(&mut self, now: u32) -> (bool, bool) {
        let old_len = self.games.len();
        self.games
            .retain(|record| (now.wrapping_sub(record.last_seen) as i32) <= 300);
        let games_changed = old_len != self.games.len();
        let old_participants = self.observed_participants.len();
        self.observed_participants
            .retain(|peer| (now.wrapping_sub(peer.last_seen) as i32) <= 360);
        let players_changed = old_participants != self.observed_participants.len();
        (games_changed, players_changed)
    }

    pub fn reset_discovery_timer(&mut self) {
        self.discovery_timer = Default::default();
    }

    /// The lobby's game ID is the sender endpoint. VERA: gamemd's receive
    /// (`0x005E018D..0x005E0233`) finds the row by name and moves its address
    /// only when the game turns open, so same-named hosts share one row; here
    /// each sender keeps its own row, and a rematch guest rejoins its original
    /// host. The usual `0x005DB720` expiry retires stale entries, and a new
    /// sender is ignored while [`MAX_LAN_GAMES`] are listed, or
    /// [`MAX_LAN_GAMES_PER_ADDRESS`] from its address.
    pub fn record_advertised_game(
        &mut self,
        endpoint: SocketAddr,
        name: String,
        open: bool,
        now: u32,
    ) {
        if let Some(record) = self
            .games
            .iter_mut()
            .find(|record| record.endpoint == endpoint)
        {
            record.name = name;
            record.open = open;
            record.last_seen = now;
        } else if self.games.len() < MAX_LAN_GAMES
            && self
                .games
                .iter()
                .filter(|record| {
                    crate::net::udp::same_host_address(record.endpoint, endpoint)
                })
                .count()
                < MAX_LAN_GAMES_PER_ADDRESS
        {
            self.games.push(DiscoveryRecord {
                endpoint,
                name,
                open,
                last_seen: now,
            });
        }
    }

    /// Keeps the latest message of its kind from each sender for BB's player
    /// list; a new row is ignored while [`MAX_LAN_PARTICIPANTS`] are held, or
    /// [`MAX_LAN_PARTICIPANTS_PER_ADDRESS`] from its address.
    pub fn record_observed_participant(
        &mut self,
        endpoint: SocketAddr,
        message: LanMessage,
        now: u32,
    ) {
        if let Some(peer) = self
            .observed_participants
            .iter_mut()
            .find(|peer| peer.endpoint == endpoint && peer.message.kind() == message.kind())
        {
            peer.message = message;
            peer.last_seen = now;
        } else if self.observed_participants.len() < MAX_LAN_PARTICIPANTS
            && self
                .observed_participants
                .iter()
                .filter(|peer| crate::net::udp::same_host_address(peer.endpoint, endpoint))
                .count()
                < MAX_LAN_PARTICIPANTS_PER_ADDRESS
        {
            self.observed_participants.push(ObservedParticipant {
                endpoint,
                message,
                last_seen: now,
            });
        }
    }

    pub fn pop_lobby_received(&mut self, session: &MatchSession) -> Option<GlobalMessage> {
        // Native5E00B0 changes BB to BD synchronously on Type7. Our slide is
        // asynchronous: retain every subsequent packet in the existing global
        // queue until MatchSession has accepted BD, including options/GO.
        // Frozen loading still owns that setup and must keep receiving progress.
        if self
            .departure
            .as_ref()
            .is_some_and(|wait| !matches!(wait.reason, DepartureReason::CancelJoin { .. }))
            || (self.admitted_host.is_some() && session.network_setup().is_none())
        {
            return None;
        }
        self.transport.as_mut()?.pop_global_received()
    }

    pub fn kick_peer(
        &mut self,
        session: &MatchSession,
        name: &str,
        keep_out: bool,
        now: u32,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(session.host(), "only the LAN host may kick a participant");
        let launch = session
            .network_setup()
            .ok_or_else(|| anyhow::anyhow!("kick requires an admitted setup"))?;
        let source = launch
            .humans
            .iter()
            .position(|human| human.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| anyhow::anyhow!("kick target is not admitted"))?;
        anyhow::ensure!(source != launch.local_player_index, "cannot kick the host");
        let endpoint = session
            .network_endpoint(source)
            .ok_or_else(|| anyhow::anyhow!("kick target has no admitted endpoint"))?;
        if keep_out {
            // Several players can share an address, so each keeps its entry.
            self.kept_out.retain(|entry| {
                (entry.until.wrapping_sub(now) as i32) > 0
                    && !(crate::net::udp::same_host_address(entry.address, endpoint)
                        && entry.name.eq_ignore_ascii_case(name))
            });
            self.kept_out.push(KeptOut {
                address: endpoint,
                name: name.to_owned(),
                until: now.wrapping_add(KICK_KEEP_OUT_BUCKETS),
            });
        }
        //5EC9F0 ->5DB600: reliable Type8/reason4 to the old node. Membership
        // remains until its Type10 reply, even after its display row is unbound.
        let mut proof = self.control_proof()?;
        if let Some(identity) = self
            .peer_admissions
            .get(&endpoint)
            .map(|record| record.identity)
        {
            proof.join_nonce = identity.join_nonce;
            proof.admission_nonce = identity.admission_nonce;
        }
        let denied = LanMessage::join_denied(4).with_session_proof(&proof)?;
        self.queue_setup(std::iter::once((
            denied.as_bytes().to_vec(),
            direct(endpoint),
        )))
    }

    /// Whether a join from `endpoint` as `name` comes from a player the host
    /// kicked less than five minutes ago.
    fn keeps_out(&self, endpoint: SocketAddr, name: &str, now: u32) -> bool {
        self.kept_out.iter().any(|entry| {
            (entry.until.wrapping_sub(now) as i32) > 0
                && (crate::net::udp::same_host_address(entry.address, endpoint)
                    || entry.name.eq_ignore_ascii_case(name))
        })
    }

    fn queue_departure(&mut self, session: &MatchSession, _now: u32) -> anyhow::Result<bool> {
        // Native5E09CD..5E0AC6 services/drains reliable direct Type10 before
        // returning. VERA retains the entire bounded batch through the same
        // setup FIFO when the larger roster/map stream fills global160.
        let packets = departure_packets(session, Some(&self.control_proof()?))?;
        self.queue_setup(packets.into_iter())
    }

    pub fn begin_departure(
        &mut self,
        session: &MatchSession,
        reason: DepartureReason,
        now: u32,
    ) -> anyhow::Result<()> {
        if self.departure.is_some() {
            return Ok(());
        }
        self.maps.cancel();
        self.deferred_setup.clear();
        self.pending_setup.clear();
        let receipt = !matches!(reason, DepartureReason::CancelJoin { .. });
        if let DepartureReason::CancelJoin { .. } = reason {
            let endpoint = self
                .pending_host
                .ok_or_else(|| anyhow::anyhow!("canceled join has no host"))?;
            let proof = LanSessionProof {
                scope: self.setup_scope.unwrap_or(SessionScope {
                    epoch: [0; 16],
                    revision: 0,
                }),
                join_nonce: self
                    .join_nonce
                    .ok_or_else(|| anyhow::anyhow!("canceled join has no attempt"))?,
                admission_nonce: self.admission_nonce.unwrap_or([0; 16]),
                version: self.build_version.clone(),
                rules_digest: String::new(),
            };
            let message =
                LanMessage::named(LanNamedMessage::CancelJoin, "")?.with_session_proof(&proof)?;
            anyhow::ensure!(
                self.queue_setup(std::iter::once((
                    message.as_bytes().to_vec(),
                    direct(endpoint)
                )))?,
                "canceled join could not enter the cleared FIFO"
            );
        } else {
            anyhow::ensure!(
                self.queue_departure(session, now)?,
                "departure could not enter the cleared FIFO"
            );
        }
        self.departure = Some(DepartureWait {
            reason,
            deadline: WallBucketTimer::start(now, 600),
            receipt,
            completed: false,
        });
        Ok(())
    }

    pub fn begin_kicked_exit(
        &mut self,
        session: &MatchSession,
        source: SocketAddr,
        now: u32,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !session.host()
                && self
                    .admitted_host
                    .as_ref()
                    .is_some_and(|(_, host)| *host == source),
            "denial is not from the admitted LAN host"
        );
        self.begin_departure(session, DepartureReason::Kicked, now)
    }

    pub fn departure_reason(&self) -> Option<DepartureReason> {
        self.departure.as_ref().map(|wait| wait.reason)
    }

    pub fn is_departing(&self) -> bool {
        self.departure.is_some()
    }

    pub fn departure_ready(&mut self, now: u32, service_ok: bool) -> Option<DepartureReason> {
        let wait = self.departure.as_ref()?;
        if wait.completed {
            return None;
        }
        let failed = !service_ok || wait.deadline.remaining(now) == 0;
        if !failed && (!wait.receipt || self.queued_setup_count() != 0) {
            return None;
        }
        if failed {
            self.pending_setup.clear();
            // Keep the same global sequence owner through a BB retry. Resetting
            // it here would replay sequence0 against the host's retained dedup
            // ring. Its bounded reliable attempts retain their old admission
            // proof, so they cannot mutate a replacement; the ordinary channel
            // timeout retires them. Unsent application work is canceled above.
        }
        let wait = self.departure.as_mut().expect("retained exit");
        wait.completed = true;
        Some(wait.reason)
    }

    fn join_offer(
        &mut self,
        endpoint: SocketAddr,
        request: &LanMessage,
        now: u32,
    ) -> anyhow::Result<PeerAdmission> {
        let LanPayload::JoinRequest(fields) = request.payload() else {
            anyhow::bail!("not a join request");
        };
        let proof = request
            .session_proof()?
            .ok_or_else(|| anyhow::anyhow!("join proof missing"))?;
        self.pending_admissions
            .retain(|entry| entry.deadline.remaining(now) != 0);
        if let Some(entry) = self.pending_admissions.iter().find(|entry| {
            entry.endpoint == endpoint && entry.identity.join_nonce == proof.join_nonce
        }) {
            anyhow::ensure!(
                entry.request == *request,
                "join attempt changed its request"
            );
            return Ok(entry.identity);
        }
        anyhow::ensure!(
            self.pending_admissions.len() < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT,
            "too many pending LAN admissions"
        );
        let identity = PeerAdmission {
            join_nonce: proof.join_nonce,
            admission_nonce: fresh_nonce()?,
        };
        self.pending_admissions.push(PendingAdmission {
            endpoint,
            request: request.clone(),
            fields,
            identity,
            deadline: WallBucketTimer::start(now, 600),
        });
        Ok(identity)
    }

    /// The offer this Confirm answers: its sender's name and join fields. Its
    /// caller, `confirm_join`, has already checked the proof is
    /// [`Self::in_room`].
    pub fn confirmed_request(
        &mut self,
        endpoint: SocketAddr,
        proof: &LanSessionProof,
        now: u32,
    ) -> Option<(String, LanJoinRequest)> {
        self.pending_admissions
            .retain(|entry| entry.deadline.remaining(now) != 0);
        self.pending_admissions
            .iter()
            .find(|entry| {
                entry.endpoint == endpoint
                    && entry.identity.join_nonce == proof.join_nonce
                    && entry.identity.admission_nonce == proof.admission_nonce
            })
            .map(|entry| (entry.request.name(), entry.fields))
    }

    pub fn peer_admission_matches(
        &self,
        endpoint: SocketAddr,
        proof: &LanSessionProof,
    ) -> bool {
        self.peer_admissions.get(&endpoint).is_some_and(|record| {
            let identity = record.identity;
            identity.join_nonce == proof.join_nonce
                && identity.admission_nonce == proof.admission_nonce
        })
    }

    pub fn commit_peer_admission(
        &mut self,
        endpoint: SocketAddr,
        name: &str,
        proof: &LanSessionProof,
    ) {
        let record = PeerAdmissionRecord::project(
            self.peer_admissions.remove(&endpoint),
            name.to_owned(),
            PeerAdmission {
                join_nonce: proof.join_nonce,
                admission_nonce: proof.admission_nonce,
            },
        );
        self.peer_admissions.insert(endpoint, record);
        self.pending_admissions
            .retain(|entry| entry.endpoint != endpoint);
    }

    pub fn remove_peer_admission(&mut self, endpoint: SocketAddr) {
        self.peer_admissions.remove(&endpoint);
    }

    fn replace_peer_admissions(
        &mut self,
        entries: impl IntoIterator<Item = (SocketAddr, String, PeerAdmission)>,
    ) {
        let mut previous = std::mem::take(&mut self.peer_admissions);
        self.peer_admissions = entries
            .into_iter()
            .map(|(endpoint, name, identity)| {
                (
                    endpoint,
                    PeerAdmissionRecord::project(previous.remove(&endpoint), name, identity),
                )
            })
            .collect();
    }

    fn send_setup_keepalives(&mut self, session: &MatchSession) -> anyhow::Result<()> {
        let Some(launch) = session.network_setup() else {
            return Ok(());
        };
        let endpoints = if session.host() {
            (0..launch.humans.len())
                .filter(|source| *source != launch.local_player_index)
                .filter_map(|source| session.network_endpoint(source))
                .collect::<Vec<_>>()
        } else {
            self.admitted_host
                .as_ref()
                .map(|(_, endpoint)| *endpoint)
                .into_iter()
                .collect()
        };
        for endpoint in endpoints {
            let mut proof = self.agreed_proof()?;
            if session.host() {
                let Some(peer) = self.peer_admissions.get(&endpoint) else {
                    continue;
                };
                // A host's probe echoes this recipient's confirmed pair. A
                // former same-endpoint join cannot renew its replacement.
                proof.join_nonce = peer.identity.join_nonce;
                proof.admission_nonce = peer.identity.admission_nonce;
            }
            let message =
                LanMessage::named(LanNamedMessage::Keepalive, &launch.local_player().name)?
                    .with_session_proof(&proof)?;
            // Probes are intentionally lossy: the existing global queue owns
            // capacity, and the next presence tick retries without a new FIFO.
            self.send(message.as_bytes(), direct(endpoint), false);
        }
        Ok(())
    }

    /// Direct launcher participants use this lease without a room join.
    /// Keep their epoch and build checks distinct at the lease boundary.
    pub fn accept_setup_keepalive(
        &mut self,
        session: &MatchSession,
        incoming: &GlobalMessage,
        message: &LanMessage,
        now: u32,
    ) -> anyhow::Result<SetupKeepalive> {
        let proof = message
            .session_proof()?
            .ok_or_else(|| anyhow::anyhow!("LAN keepalive has no confirmed proof"))?;
        if message.kind() != LanMessageKind::Keepalive
            || self.departure.is_some()
            || !self
                .setup_scope
                .is_some_and(|scope| scope.epoch == proof.scope.epoch)
            || if session.host() {
                !self.peer_admission_matches(incoming.source, &proof)
            } else {
                !self
                    .admitted_host
                    .as_ref()
                    .is_some_and(|(_, endpoint)| *endpoint == incoming.source)
                    || self.join_nonce != Some(proof.join_nonce)
                    || self.admission_nonce != Some(proof.admission_nonce)
            }
        {
            return Ok(SetupKeepalive::Ignored);
        }
        let Some(source) = session.network_endpoint_source(incoming.source) else {
            return Ok(SetupKeepalive::Ignored);
        };
        let Some(launch) = session.network_setup() else {
            return Ok(SetupKeepalive::Ignored);
        };
        let Some(record) = self.peer_admissions.get_mut(&incoming.source) else {
            return Ok(SetupKeepalive::Ignored);
        };
        if source == launch.local_player_index
            || !record.name.eq_ignore_ascii_case(&message.name())
            || !launch.humans[source]
                .name
                .eq_ignore_ascii_case(&record.name)
        {
            return Ok(SetupKeepalive::Ignored);
        }
        // VERA: a direct spawn's participants derive scope and nonces from
        // the launch alone, so one of another build or other rules files
        // gets here. It could never start; name it rather than let its
        // lease run out. A LAN room refused another build at its join.
        if proof.version != self.build_version {
            return Ok(if self.preadmitted {
                SetupKeepalive::OtherBuild(record.name.clone())
            } else {
                SetupKeepalive::Ignored
            });
        }
        if self.preadmitted
            && self
                .setup_agreement
                .as_ref()
                .is_some_and(|agreement| agreement.rules_digest != proof.rules_digest)
        {
            return Ok(SetupKeepalive::OtherRules(record.name.clone()));
        }
        if record
            .heartbeat_sequence
            .is_some_and(|last| incoming.sequence.wrapping_sub(last) as i32 <= 0)
        {
            return Ok(SetupKeepalive::Ignored);
        }
        // Global already owns each sender's sequence. Reordered/duplicated
        // probes cannot renew a lease; a new confirmed nonce resets this view.
        record.heartbeat_sequence = Some(incoming.sequence);
        record.lease = Some(WallBucketTimer::start(now, SETUP_PEER_LEASE));
        Ok(SetupKeepalive::Renewed)
    }

    pub fn expired_setup_peer(
        &mut self,
        session: &MatchSession,
        now: u32,
    ) -> Option<(usize, SocketAddr)> {
        let launch = session.network_setup()?;
        for source in 0..launch.humans.len() {
            if source == launch.local_player_index {
                continue;
            }
            let Some(endpoint) = session.network_endpoint(source) else {
                continue;
            };
            if !session.host()
                && !self
                    .admitted_host
                    .as_ref()
                    .is_some_and(|(_, host)| *host == endpoint)
            {
                continue;
            }
            let Some(record) = self.peer_admissions.get_mut(&endpoint) else {
                continue;
            };
            let lease = record
                .lease
                .get_or_insert_with(|| WallBucketTimer::start(now, SETUP_PEER_LEASE));
            if lease.remaining(now) == 0 {
                return Some((source, endpoint));
            }
        }
        None
    }

    pub fn retire_setup_peer(&mut self, endpoint: SocketAddr) -> bool {
        let host_left = self
            .admitted_host
            .as_ref()
            .is_some_and(|(_, host)| *host == endpoint);
        if host_left {
            // Drop all old setup/map intent before the normal HostLeft slide.
            // MatchSession's existing return owner still performs membership
            // teardown; no subsequent old callback can restart a transfer.
            if let Some(transport) = self.transport.as_mut() {
                for endpoint in self.peer_admissions.keys() {
                    transport.global_mut().cancel_sends_to_endpoint(*endpoint);
                }
            }
            self.clear_setup();
        } else {
            self.peer_admissions.remove(&endpoint);
            self.pending_setup
                .retain(|(_, destination)| *destination != direct(endpoint));
            if let Some(transport) = self.transport.as_mut() {
                transport.global_mut().cancel_sends_to_endpoint(endpoint);
            }
        }
        host_left
    }

    pub fn accepts_participant(
        &self,
        host: bool,
        endpoint: SocketAddr,
        name: &str,
        proof: &LanSessionProof,
    ) -> bool {
        // VERA's host admits only Confirm. Guests assemble the host-approved
        // snapshot through native Type3, never an arbitrary same-epoch sender.
        !host
            && self.in_room(proof)
            && self
                .peer_admissions
                .get(&endpoint)
                .is_some_and(|record| record.name.eq_ignore_ascii_case(name))
            && self.peer_admission_matches(endpoint, proof)
    }

    /// Cancel only this request/challenge. In particular an old zero-challenge
    /// request can retire its proposal, but can never revoke an admitted peer.
    pub fn cancel_peer_admission(
        &mut self,
        endpoint: SocketAddr,
        proof: &LanSessionProof,
    ) -> bool {
        self.pending_admissions.retain(|entry| {
            !(entry.endpoint == endpoint
                && entry.identity.join_nonce == proof.join_nonce
                && (proof.admission_nonce == [0; 16]
                    || proof.admission_nonce == entry.identity.admission_nonce))
        });
        let admitted = self.in_room(proof) && self.peer_admission_matches(endpoint, proof);
        if admitted {
            self.peer_admissions.remove(&endpoint);
        }
        admitted
    }

    pub fn accept_cancel_receipt(
        &mut self,
        endpoint: SocketAddr,
        proof: &LanSessionProof,
    ) -> bool {
        if !self.correlates_join_reply(endpoint, proof)
            || proof.version != self.build_version
            || proof.admission_nonce != self.admission_nonce.unwrap_or([0; 16])
        {
            return false;
        }
        if let Some(wait) = self.departure.as_mut()
            && matches!(wait.reason, DepartureReason::CancelJoin { .. })
        {
            wait.receipt = true;
            return true;
        }
        false
    }

    pub fn apply_start_timing(&mut self, host: bool, completed: bool) {
        if let Some(transport) = self.transport.as_mut() {
            let timing =
                RetryTiming::lan_start(host, completed, || transport.global().mean_response_time());
            transport.set_retry_timing(timing, true);
            if !host && completed {
                //5DD9FD ->540D10 overrides only the primary-global channel.
                transport
                    .global_mut()
                    .set_timing(RetryTiming::LAN_GUEST_COMPLETED_GLOBAL);
            }
        }
    }

    /// BC/BD Back stays inside5DC350's lobby visit (5DC93E..5DC985).
    /// Admission and pending app work end; global transport history survives.
    pub fn clear_setup(&mut self) {
        self.loading_drain = None;
        self.maps.cancel();
        self.online_timing = None;
        self.online_restore = false;
        self.early_departure = None;
        self.setup_scope = None;
        self.automation_consent = Default::default();
        self.setup_agreement = None;
        self.received_options = None;
        self.last_mod_mismatch_announced = None;
        self.join_nonce = None;
        self.admission_nonce = None;
        self.pending_admissions.clear();
        self.peer_admissions.clear();
        self.selected_game = None;
        self.pending_host = None;
        self.admitted_host = None;
        self.departure = None;
        self.deferred_setup.clear();
        self.pending_setup.clear();
        // A kick keeps a player out of that room only, as online.
        self.kept_out.clear();
        self.setup_reassembly = Default::default();
        self.force_query = false;
        self.force_presence = true;
    }

    fn restart_visit(&mut self) {
        self.clear_setup();
        self.games.clear();
        self.observed_participants.clear();
        self.discovery_timer = Default::default();
        self.query_timer = Default::default();
        self.presence_timer = Default::default();
        if let Some(transport) = self.transport.as_mut() {
            transport.reset_session();
            transport.set_retry_timing(LOBBY_RETRY_TIMING, true);
        }
    }

    /// The selection handlers' calls of `0x005DF9E0`. A click on another row
    /// forces discovery, the game query and presence (the `0x549` handler at
    /// `0x005DDD12`); its change test at `0x005DDCFF` skips the call for the
    /// selected row. `0x005DB9B0` clamping a selection past the shortened list
    /// forces only the query (`0x005DB9FF`).
    pub fn select_game(&mut self, game_id: Option<u64>, change: LanSelectionChange) {
        self.selected_game = game_id;
        match change {
            LanSelectionChange::Unchanged => {}
            LanSelectionChange::Changed => {
                self.discovery_timer = Default::default();
                self.force_query = true;
                self.force_presence = true;
            }
            LanSelectionChange::Clamped => self.force_query = true,
        }
    }

    /// `0x005DF9E0`'s timers: the broadcasts due at `now`, each restarted.
    fn due_broadcasts(&mut self, now: u32, host_setup: bool) -> DueBroadcasts {
        // A direct spawn has no lobby to discover or query; it only renews the
        // admitted peers' setup leases.
        let lobby = !self.preadmitted;
        let due = DueBroadcasts {
            discovery: lobby && self.discovery_timer.remaining(now) == 0 && !host_setup,
            query: lobby && (self.force_query || self.query_timer.remaining(now) == 0),
            presence: self.force_presence || self.presence_timer.remaining(now) == 0,
        };
        if due.discovery {
            self.discovery_timer = WallBucketTimer::start(now, 120);
        }
        if due.query {
            self.query_timer = WallBucketTimer::start(now, 35);
            self.force_query = false;
        }
        if due.presence {
            self.presence_timer = WallBucketTimer::start(now, 83);
            self.force_presence = false;
        }
        due
    }

    pub fn admitted_host(&self) -> Option<(&str, SocketAddr)> {
        self.admitted_host
            .as_ref()
            .map(|(name, endpoint)| (name.as_str(), *endpoint))
    }

    pub fn pending_host(&self) -> Option<SocketAddr> {
        self.pending_host
    }

    pub fn clear_pending_host(&mut self) {
        self.pending_host = None;
    }

    pub fn join_nonce(&self) -> Option<[u8; 16]> {
        self.join_nonce
    }

    pub fn admission_nonce(&self) -> Option<[u8; 16]> {
        self.admission_nonce
    }

    pub fn begin_join_attempt(&mut self, peer: SocketAddr, nonce: [u8; 16]) {
        self.automation_consent=Default::default();
        self.pending_host = Some(peer);
        self.join_nonce = Some(nonce);
        self.admission_nonce = None;
    }

    pub fn record_join_challenge(&mut self, scope: SessionScope, admission_nonce: [u8; 16]) {
        self.setup_scope = Some(scope);
        self.admission_nonce = Some(admission_nonce);
    }

    pub fn accept_join_confirmed(
        &mut self,
        scope: SessionScope,
        host_endpoint: SocketAddr,
        host_name: String,
    ) {
        self.setup_scope = Some(scope);
        let record = PeerAdmissionRecord::project(
            self.peer_admissions.remove(&host_endpoint),
            host_name.clone(),
            PeerAdmission {
                join_nonce: [0; 16],
                admission_nonce: [0; 16],
            },
        );
        self.peer_admissions.insert(host_endpoint, record);
        self.admitted_host = Some((host_name, host_endpoint));
        self.pending_host = None;
        self.force_query = true;
        self.force_presence = true;
    }

    pub fn set_force_presence(&mut self) {
        self.force_presence = true;
    }

    pub fn is_preadmitted(&self) -> bool {
        self.preadmitted
    }

    pub fn receive_extended_fragment(
        &mut self,
        bytes: &[u8],
        now: u32,
    ) -> anyhow::Result<Option<(crate::net::lan_messages::extended_setup::SetupKind, Vec<u8>)>> {
        Ok(self.setup_reassembly.receive(bytes, now)?)
    }

    pub fn extend_deferred_setup(
        &mut self,
        incoming: impl IntoIterator<Item = NetworkSetupRequest>,
    ) {
        self.deferred_setup.extend(incoming);
    }

    pub fn take_deferred_setup(&mut self) -> VecDeque<NetworkSetupRequest> {
        std::mem::take(&mut self.deferred_setup)
    }

    pub fn retain_deferred_setup(&mut self, f: impl FnMut(&NetworkSetupRequest) -> bool) {
        self.deferred_setup.retain(f);
    }

    pub fn take_maps(&mut self) -> maps::Transfers {
        std::mem::take(&mut self.maps)
    }

    pub fn put_maps(&mut self, maps: maps::Transfers) {
        self.maps = maps;
    }

    pub fn cancel_maps(&mut self) {
        self.maps.cancel();
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DueBroadcasts {
    discovery: bool,
    query: bool,
    presence: bool,
}

/// Open the LAN service sockets unless a capture owns its own service or an
/// online relay retirement is still draining.
pub fn open_service(
    lan_service: &mut Option<LanService>,
    build_version: String,
    capture_running: bool,
) -> Result<(), LanOpenError> {
    // Every capture owns its service: scripted ones run without sockets, and
    // live ones install theirs before clicking Network (movies/lan/live.rs).
    if capture_running {
        return Ok(());
    }
    if online_retirement_pending(lan_service.as_ref()) {
        return Err(LanOpenError::WaitingForOnlineDeparture);
    }
    if lan_service.is_some() {
        return Ok(());
    }
    let service = LanService::open(build_version)
        .and_then(|mut service| {
            service.start_io_pump()?;
            Ok(service)
        })
        .map_err(LanOpenError::Io)?;
    *lan_service = Some(service);
    Ok(())
}

/// The LAN visit could not open its sockets, so nothing it shows works.
/// Scripted captures run without sockets on purpose.
pub fn unavailable(capture_running: bool, lan_service: Option<&LanService>) -> bool {
    lan_service.is_none() && !capture_running
}

pub fn leave_setup(lan_service: Option<&mut LanService>) {
    if let Some(service) = lan_service {
        service.clear_setup();
    }
}

/// A new PrepareSession visit reaches 5DB680 -> 540A80 before 5DC350.
/// Reuse the portable socket pair, with freshly initialized channel state.
#[must_use]
pub fn restart_lobby_visit(
    sim_runtime: &SimHost,
    live_network: &mut Option<LiveCommandSession>,
    network_quality: &mut NetworkQualityStats,
    session: &mut MatchSession,
    lan_service: &mut Option<LanService>,
) -> Option<NetworkQualityReport> {
    let report = return_transport(
        sim_runtime,
        live_network,
        network_quality,
        session,
        lan_service,
    );
    if let Some(service) = lan_service.as_mut() {
        service.restart_visit();
    }
    report
}

/// Begin the asynchronous Type10 Back departure on the LAN service. The caller
/// preserves the setup profile and locks the setup dialog for departure.
pub fn begin_setup_back(
    lan_service: Option<&mut LanService>,
    session: &MatchSession,
) -> anyhow::Result<()> {
    let now = crate::app::match_runtime::frame_pacer::frame_bucket(
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    );
    lan_service
        .ok_or_else(|| anyhow::anyhow!("no LAN service"))?
        .begin_departure(session, DepartureReason::Back, now)
}

/// The error for a step that finds no LAN service. Each packet, request and
/// poll step runs while the visit holds one, but a step can close the visit
/// part way (a failed launch, a departure or a kick reaches `close`), so a
/// later step of the same pass ends with this error instead of a panic.
pub fn closed_visit() -> anyhow::Error {
    anyhow::anyhow!("the LAN visit has closed")
}

pub fn fresh_nonce() -> anyhow::Result<[u8; 16]> {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!("OS multiplayer nonce generation failed"))?;
    anyhow::ensure!(nonce != [0; 16], "OS multiplayer nonce generation failed");
    Ok(nonce)
}

pub fn endpoint_id(endpoint: SocketAddr) -> u64 {
    match endpoint {
        // Keep the established IPv4 discovery ids stable.
        SocketAddr::V4(endpoint) => {
            (u64::from(u32::from(*endpoint.ip())) << 16) | u64::from(endpoint.port())
        }
        SocketAddr::V6(endpoint) => {
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            for byte in endpoint
                .ip()
                .octets()
                .into_iter()
                .chain(endpoint.port().to_be_bytes())
                .chain(endpoint.scope_id().to_be_bytes())
            {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash
        }
    }
}

pub fn compatibility(process_assets: &ProcessAssets) -> Option<LanCompatibility> {
    let hashes = process_assets.native_ini_hashes()?;
    Some(LanCompatibility {
        field_0x43: hashes.rules,
        field_0x47: hashes.ai,
        field_0x4b: hashes.art,
        field_0x4f: crate::ui::wol_lobby::EX_INFO_VERSION as u32,
    })
}

pub fn local_name_or(session: &MatchSession, fallback: &str) -> String {
    session
        .network_setup()
        .map(|launch| launch.local_player().name.clone())
        .unwrap_or_else(|| fallback.to_owned())
}

pub fn send(
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    message: &LanMessage,
    destination: GlobalDestination,
    reliable: bool,
) -> bool {
    send_bytes(
        lan_service,
        live_network,
        message.as_bytes(),
        destination,
        reliable,
    )
}

pub fn direct(endpoint: SocketAddr) -> GlobalDestination {
    GlobalDestination::Direct {
        endpoint,
        port_override: 0,
    }
}

pub fn service_transport(
    window_hidden: bool,
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    sim_runtime: &mut SimHost,
    now: u32,
) -> bool {
    if let Some(live) = live_network {
        live.set_presentation_hidden(window_hidden);
        if let Some(service) = lan_service {
            LanService::flush_setup_queue(&mut service.pending_setup, &mut *live.global_mut());
        }
        if let Some(runtime) = sim_runtime.write_sim(SimWrite::Network) {
            live.service_pending_commands(&mut runtime.simulation.network_command_queues(), now);
        } else {
            live.service_transport(now);
        }
        true
    } else if let Some(transport) = lan_service.and_then(|s| s.transport.as_mut()) {
        let report = transport.service(now);
        !report.delivery_failed()
    } else {
        true
    }
}

pub fn accepts_online_application_packet(payload: &[u8], live: bool, loading: bool) -> bool {
    live || loading::is_progress(payload) || (loading && is_departure(payload))
}

fn is_departure(payload: &[u8]) -> bool {
    payload
        .get(..4)
        .is_some_and(|kind| kind == LanMessageKind::Departure.raw().to_le_bytes())
}

/// A LAN stage continues on the same socket and admitted global scope.
/// Clear private command traffic before loading its successor.
pub fn hold_transport_for_continuation(
    lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session_mode: SessionMode,
) {
    if session_mode != SessionMode::Lan {
        return;
    }
    if let (Some(service), Some(live)) = (lan_service, live_network.take()) {
        let mut transport = live.into_transport();
        transport.connections_mut().reset();
        service.transport = Some(transport);
    }
}

pub fn advance_campaign_transport(
    lan_service: Option<&mut LanService>,
    live_network: &mut Option<LiveCommandSession>,
    receipts: Vec<GlobalMessage>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let service = lan_service.context("no LAN campaign service")?;
    let scope = service.setup_scope.context("no LAN campaign scope")?;
    let live = live_network.take().context("no LAN campaign transport")?;
    let mut transport = live.into_transport();
    let next = transport.advance_lan_stage_scope(scope, receipts);
    service.transport = Some(transport);
    service.setup_scope = Some(next?);
    service.pending_setup.clear();
    Ok(())
}

mod automation;
pub use automation::is_control as is_automation_control;
pub mod cooperative;
mod gameplay;
pub mod loading;
pub mod lobby;
pub mod maps;
mod online;
pub mod options;
pub mod picks;
pub mod setup_room;

pub use gameplay::{install_gameplay, relay_holds_place, return_transport, send_bytes, send_sources};
pub use loading::LoadingNetworkService;
pub use lobby::{
    active_game_name, admits_participant, chat_line, chat_packet, confirmed_join_message,
    join_denial, offer_join, send_join_denial,
};
pub use online::{
    DirectAdmission, apply_online_timing, begin_online_latency_probe, has_online_relay_route,
    install_online_transport, leave_failed_start, mark_online_restore, online_peer_round_trips,
    online_restore, renew_online_relay,
};
pub use setup_room::{
    admitted_host_room, announce, ensure_host_source, force_presence, prepare_host_timing,
    remote_sources, setup_liveness_active, short_options,
};

fn campaign_control_scope(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
    session: &MatchSession,
) -> Option<(Option<SessionScope>, u32)> {
    let attempt = session.campaign_room()?.attempt;
    let scope = match session.network_return_context()?.session_mode() {
        SessionMode::Lan => Some(lan_service?.setup_scope()?),
        SessionMode::Wol if live_network.is_some() => None,
        _ => return None,
    };
    Some((scope, attempt))
}

/// The admitted transport peer, not the role source sorted by the manifest.
pub fn campaign_host_source(
    lan_service: Option<&LanService>,
    session: &MatchSession,
) -> Option<usize> {
    if session.host() {
        return crate::app::match_runtime::network_match::local_source(session);
    }
    let (_, endpoint) = lan_service?.admitted_host.as_ref()?;
    session.network_endpoint_source(*endpoint)
}

pub enum CampaignControlSend {
    Immediate,
    Queued(crate::net::global::GlobalBatch),
}

pub fn send_campaign_control(
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
    recipients: &[usize],
    signal: crate::net::lan_messages::extended_setup::campaign::Signal,
) -> Option<CampaignControlSend> {
    use crate::net::lan_messages::extended_setup::campaign::{Record, Signal};
    let (scope, attempt) =
        campaign_control_scope(lan_service.as_deref(), live_network.as_deref(), session)?;
    let bytes = Record {
        scope,
        attempt,
        signal,
    }
    .encode();
    let endpoints = recipients
        .iter()
        .map(|&source| session.network_endpoint(source))
        .collect::<Option<Vec<_>>>()?;
    if matches!(signal, Signal::StageAbort | Signal::NarrativeAbort { .. }) {
        // Both callers reset the match transport before the next I/O poll.
        // Write these terminal records on the still-admitted route now.
        let sent = if let Some(live) = live_network {
            live.send_terminal_global(&bytes, &endpoints)
        } else if let Some(transport) = lan_service.and_then(|service| service.transport.as_mut()) {
            transport.send_terminal_global(&bytes, &endpoints)
        } else {
            return None;
        };
        if let Err(error) = sent {
            log::warn!("Cannot send campaign abort before leaving the match: {error}");
            return None;
        }
        return Some(CampaignControlSend::Immediate);
    }
    let batch = if let Some(live) = live_network {
        live.global_mut().send_reliable_batch(&bytes, &endpoints)
    } else {
        lan_service?
            .transport
            .as_mut()?
            .global_mut()
            .send_reliable_batch(&bytes, &endpoints)
    }?;
    Some(CampaignControlSend::Queued(batch))
}

/// Decode and scope-check one incoming campaign control record. Returns
/// `Ok(None)` when the packet belongs to another scope or a disconnected peer.
pub fn decode_campaign_control(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
    session: &MatchSession,
    incoming: &GlobalMessage,
) -> anyhow::Result<Option<(usize, crate::net::lan_messages::extended_setup::campaign::Record)>> {
    use crate::net::lan_messages::extended_setup::campaign::Record;
    let Some(record) = Record::decode(&incoming.payload) else {
        anyhow::bail!("invalid campaign control record");
    };
    if campaign_control_scope(lan_service, live_network, session)
        != Some((record.scope, record.attempt))
    {
        return Ok(None);
    }
    let Some(source) = session
        .network_endpoint_source(incoming.source)
        .filter(|source| session.network_connected_source_indices().contains(source))
    else {
        return Ok(None);
    };
    Ok(Some((source, record)))
}

/// Drain queued in-match / cooperative-round send requests. Callers drain
/// loading reports (`LanService::drain_loading_reports`) and cancel failed
/// loading before calling this so a retiring attempt cannot send stale traffic.
pub fn drain_match_requests(
    mut lan_service: Option<&mut LanService>,
    mut live_network: Option<&mut LiveCommandSession>,
    session: &mut MatchSession,
    sim_runtime: &SimHost,
    fallback_local_name: impl FnOnce() -> String,
) {
    use crate::app::match_runtime::session::NetworkSendRequest;
    let requests = session.take_network_send_requests();
    if requests.is_empty() {
        return;
    }
    let fallback_local_name = fallback_local_name();
    for request in requests {
        match request {
            NetworkSendRequest::ProposeKick { target_source } => {
                if let Some(runtime) = sim_runtime.runtime()
                    && let Some(message) =
                        crate::app::match_runtime::network_match::encode_kick_proposal(
                            session,
                            &runtime.simulation,
                            target_source,
                        )
                {
                    let local = crate::app::match_runtime::network_match::local_source(session);
                    let sources: Vec<_> = session
                        .network_connected_source_indices()
                        .iter()
                        .copied()
                        .filter(|source| Some(*source) != local)
                        .collect();
                    send_sources(
                        lan_service.as_deref_mut(),
                        live_network.as_deref_mut(),
                        session,
                        &message,
                        sources,
                    );
                }
            }
            NetworkSendRequest::Chat {
                recipients,
                text,
                scope,
            } => {
                // BC6's chat writes [0x7EEF2C] (0x0046E126).
                let color = if session.cooperative_round().is_some() {
                    crate::ui::wol_chat::PUBLIC_COLOR as i32
                } else {
                    crate::app::match_runtime::network_match::local_source(session).map_or(
                        -2,
                        |local| {
                            crate::app::match_runtime::network_match::participant_color(
                                session, local,
                            )
                        },
                    )
                };
                let game_name = active_game_name(lan_service.as_deref(), session).unwrap_or_default();
                if let Ok(mut message) = LanMessage::in_game_chat(
                    &local_name_or(session, &fallback_local_name),
                    color as u32,
                    &game_name,
                    &text,
                ) {
                    message.tag_chat_scope(scope);
                    send_sources(
                        lan_service.as_deref_mut(),
                        live_network.as_deref_mut(),
                        session,
                        message.as_bytes(),
                        recipients,
                    );
                }
            }
            NetworkSendRequest::Taunt { recipients, byte } => {
                let color = crate::app::match_runtime::network_match::local_source(session).map_or(
                    -2,
                    |local| {
                        crate::app::match_runtime::network_match::participant_color(session, local)
                    },
                );
                let game_name = active_game_name(lan_service.as_deref(), session).unwrap_or_default();
                if let Ok(message) = LanMessage::in_game_taunt(
                    &local_name_or(session, &fallback_local_name),
                    color as u32,
                    &game_name,
                    byte,
                ) {
                    send_sources(
                        lan_service.as_deref_mut(),
                        live_network.as_deref_mut(),
                        session,
                        message.as_bytes(),
                        recipients,
                    );
                }
            }
            NetworkSendRequest::Beacon(record) => {
                if let Ok(message) = crate::net::lan_messages::ingame::BeaconMessage::new(
                    &local_name_or(session, &fallback_local_name),
                    record,
                ) {
                    let peers: Vec<_> = crate::app::match_runtime::network_match::nodes(session)
                        .into_iter()
                        .skip(1)
                        .collect();
                    send_sources(
                        lan_service.as_deref_mut(),
                        live_network.as_deref_mut(),
                        session,
                        message.as_bytes(),
                        peers,
                    );
                }
            }
            NetworkSendRequest::BeaconText { house, slot, text } => {
                if let Ok(message) = LanMessage::beacon_text(
                    &local_name_or(session, &fallback_local_name),
                    house,
                    slot,
                    &text,
                ) {
                    let peers: Vec<_> = crate::app::match_runtime::network_match::nodes(session)
                        .into_iter()
                        .skip(1)
                        .collect();
                    send_sources(
                        lan_service.as_deref_mut(),
                        live_network.as_deref_mut(),
                        session,
                        message.as_bytes(),
                        peers,
                    );
                }
            }
            // BC6's records; an ordinary Battle match never emits them.
            other => {
                let mode = session
                    .active_mode(sim_runtime.runtime().map(|rt| rt.simulation.session()));
                cooperative::send(
                    lan_service.as_deref_mut(),
                    live_network.as_deref_mut(),
                    session,
                    mode,
                    &fallback_local_name,
                    other,
                );
            }
        }
    }
}

pub fn close(
    lan_service: &mut Option<LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
    fallback_local_name: &str,
) {
    if let Some(service) = lan_service.as_mut() {
        if let Some(transport) = service.transport.as_mut()
            && transport.relay_source().is_some()
        {
            service.online_closing = true;
            transport.retire_relay();
        }
        if service.online_closing {
            // Keep the worker running. A one-shot final service followed by
            // Drop would lose either Leave or its acknowledgement under loss.
            if service
                .transport
                .as_ref()
                .is_some_and(LanUdpTransport::relay_retirement_pending)
            {
                return;
            }
            *lan_service = None;
            return;
        }
    }
    // A room, loading screen or match drops an unproven departure, so one
    // sent from there carries this visit's proof and goes to each player too.
    let proof = lan_service
        .as_ref()
        .and_then(|service| service.control_proof().ok());
    let packets = departure_packets(session, proof.as_ref()).or_else(|_| {
        LanMessage::named(
            LanNamedMessage::Departure,
            &local_name_or(session, fallback_local_name),
        )
        .map(|message| {
            vec![(
                message.as_bytes().to_vec(),
                GlobalDestination::Broadcast { port_override: 0 },
            )]
        })
    });
    if let Ok(packets) = packets {
        let mut live = live_network;
        for (bytes, destination) in packets {
            send_bytes(
                lan_service.as_mut(),
                live.as_deref_mut(),
                &bytes,
                destination,
                false,
            );
        }
        if let Some(transport) = lan_service
            .as_mut()
            .and_then(|service| service.transport.as_mut())
        {
            transport.service_before_close(
                crate::app::match_runtime::frame_pacer::wall_clock_bucket,
            );
        }
    }
    *lan_service = None;
}

/// The local player's departure to each other admitted player and the
/// broadcast address, carrying `proof` when the visit has one.
fn departure_packets(
    session: &MatchSession,
    proof: Option<&LanSessionProof>,
) -> anyhow::Result<Vec<(Vec<u8>, GlobalDestination)>> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("departure requires an admitted setup"))?;
    let mut message = LanMessage::named(LanNamedMessage::Departure, &launch.local_player().name)?;
    if let Some(proof) = proof {
        message = message.with_session_proof(proof)?;
    }
    let mut packets = (0..launch.humans.len())
        .filter(|source| *source != launch.local_player_index)
        .filter_map(|source| session.network_endpoint(source))
        .map(|endpoint| (message.as_bytes().to_vec(), direct(endpoint)))
        .collect::<Vec<_>>();
    packets.push((message.as_bytes().to_vec(), GlobalDestination::BROADCAST));
    Ok(packets)
}

pub fn online_retirement_pending(lan_service: Option<&LanService>) -> bool {
    lan_service.is_some_and(|service| {
        service.online_closing
            || service
                .transport
                .as_ref()
                .is_some_and(LanUdpTransport::relay_retirement_pending)
    })
}

/// Resume only a previously requested online close. This remains reachable
/// from Main Menu after the HTTP visit and MatchSession context are retired.
pub fn poll_online_retirement(lan_service: &mut Option<LanService>) {
    let Some(service) = lan_service.as_mut().filter(|service| service.online_closing) else {
        return;
    };
    if let Some(transport) = service.transport.as_mut() {
        transport.service(crate::app::match_runtime::frame_pacer::wall_clock_bucket());
        if transport.relay_retirement_pending() {
            return;
        }
    }
    *lan_service = None;
}

fn gameplay_connections(
    session: &MatchSession,
    sim: &crate::sim::world::Simulation,
    timing: RetryTiming,
) -> anyhow::Result<(i8, u32, LanConnections)> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("LAN startup has no admitted roster"))?;
    let local = launch.local_player_index;
    let local_house = crate::app::match_runtime::network_match::source_house(session, sim, local)
        .ok_or_else(|| anyhow::anyhow!("local LAN participant has no constructed House"))?;
    let connected = session.network_connected_source_indices();
    anyhow::ensure!(
        connected.contains(&local),
        "gameplay requires the frozen local participant"
    );
    // DestroyConnection (0x005DA750) retires loading sources at 0x005DAA8A.
    // Its historical endpoint remains part of the original admission, but
    // must not recreate a private channel when surviving gameplay installs.
    let peers: Vec<_> = connected
        .iter()
        .copied()
        .filter(|source| *source != local)
        .map(|source| {
            let house =
                crate::app::match_runtime::network_match::source_house(session, sim, source)
                    .ok_or_else(|| anyhow::anyhow!("LAN source {source} has no constructed House"))?;
            let endpoint = session
                .network_endpoint(source)
                .ok_or_else(|| anyhow::anyhow!("LAN source {source} has no accepted endpoint"))?;
            Ok((house, endpoint))
        })
        .collect::<anyhow::Result<_>>()?;
    let seed = session
        .network_start_seed()
        .ok_or_else(|| anyhow::anyhow!("LAN startup has no agreed seed"))?;
    let config = LanConnectionConfig {
        max_peers: crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT - 1,
        ..Default::default()
    };
    let mut connections = LanConnections::new(config, timing);
    for (house, endpoint) in peers {
        connections.add_peer(house, endpoint)?;
    }
    Ok((i8::try_from(local_house)?, seed, connections))
}

#[cfg(all(test, tests_app_services))]
pub(crate) fn loading_test_pair() -> (
    LanService,
    MatchSession,
    crate::app::match_bootstrap::LoadingStartup,
    LanService,
    MatchSession,
    crate::app::match_bootstrap::LoadingStartup,
) {
    let mut host = tests::service();
    let mut guest = tests::service();
    let host_address = host.transport.as_ref().unwrap().primary_addr().unwrap();
    let guest_address = guest.transport.as_ref().unwrap().primary_addr().unwrap();
    let mut host_session = tests::session(true, guest_address);
    let mut guest_session = tests::session(false, host_address);
    for (service, peer) in [(&mut host, guest_address), (&mut guest, host_address)] {
        service
            .transport
            .as_mut()
            .unwrap()
            .set_broadcast_targets(&[peer])
            .unwrap();
        service
            .transport
            .as_mut()
            .unwrap()
            .prepare_lan_scope(service.setup_scope.unwrap())
            .unwrap();
    }
    host_session.prepare_network_timing(2, || 0).unwrap();
    guest_session.prepare_network_timing(2, || 0).unwrap();
    let host_startup = host_session.freeze_network_start(77, None).unwrap();
    let guest_startup = guest_session.freeze_network_start(77, None).unwrap();
    (
        host,
        host_session,
        host_startup,
        guest,
        guest_session,
        guest_startup,
    )
}

/// Non-transmitting OS route probe for the host's primary local address.
/// No packets are sent on the wire; falls back to loopback if unrouted.
fn probe_local_ip() -> IpAddr {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        for (bind, target) in [
            ("0.0.0.0:0", "1.1.1.1:80"),
            ("[::]:0", "[2606:4700:4700::1111]:80"),
        ] {
            if let Ok(socket) = std::net::UdpSocket::bind(bind)
                && socket.connect(target).is_ok()
                && let Ok(local) = socket.local_addr()
            {
                let ip = local.ip();
                if !ip.is_unspecified() {
                    return ip;
                }
            }
        }
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// Formats a host share address, omitting the port when it is the default LAN port.
fn format_share_address(ip: IpAddr, port: u16) -> String {
    if port == DEFAULT_LAN_PORT {
        ip.to_string()
    } else {
        SocketAddr::new(ip, port).to_string()
    }
}

#[cfg(any(target_os = "horizon", all(test, tests_app_services)))]
fn subnet_broadcast_from_c_quads(ip: &[u8], mask: &[u8]) -> Option<Ipv4Addr> {
    fn parse_quad(text: &[u8]) -> Option<Ipv4Addr> {
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        core::str::from_utf8(&text[..end]).ok()?.trim().parse().ok()
    }
    let ip = parse_quad(ip)?;
    let netmask = u32::from(parse_quad(mask)?);
    let hosts = !netmask;
    // A subnet needs contiguous host bits, a host and a broadcast address.
    if netmask == 0 || hosts < 3 || hosts & (hosts + 1) != 0 {
        return None;
    }
    let address = u32::from(ip);
    let host = address & hosts;
    if ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() || host == 0 || host == hosts {
        return None;
    }
    Some(Ipv4Addr::from(address | hosts))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn sanitize_transport_status(raw: &str) -> String {
    const MAX_STATUS_CHARS: usize = 160;
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_STATUS_CHARS {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(MAX_STATUS_CHARS).collect();
        out.push_str("...");
        out
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug)]
struct WasmNetTransportBridge(std::sync::Arc<vera20k_wasm_net::NetTransportIo>);

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl crate::net::udp::VirtualTransportIo for WasmNetTransportBridge {
    fn try_send(&self, packet: crate::net::udp::VirtualPacket) -> std::io::Result<()> {
        self.0.try_send(vera20k_wasm_net::NetDatagram {
            peer: packet.peer,
            src_port: packet.src_port,
            dst_port: packet.dst_port,
            payload: packet.payload,
        })
    }

    fn try_recv(&self) -> Option<crate::net::udp::VirtualPacket> {
        let pkt = self.0.try_recv()?;
        Some(crate::net::udp::VirtualPacket {
            peer: pkt.peer,
            src_port: pkt.src_port,
            dst_port: pkt.dst_port,
            payload: pkt.payload,
        })
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
struct NetTransportRuntime {
    decl: crate::assets::mod_definition::NetTransportDecl,
    handle: vera20k_wasm_net::NetTransportHandle,
    ready_announced: bool,
    last_error_announced: Option<String>,
    pending_notices: VecDeque<String>,
}

#[cfg(all(test, tests_app_services))]
mod tests;

#[cfg(all(test, tests_app_services))]
mod share_address_tests {
    use super::*;
    use std::net::Ipv6Addr;

    #[test]
    fn format_share_address_omits_default_port_only() {
        assert_eq!(
            format_share_address(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)), DEFAULT_LAN_PORT),
            "192.168.1.42"
        );
        assert_eq!(
            format_share_address(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)), 2345),
            "192.168.1.42:2345"
        );
        assert_eq!(
            format_share_address(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)), DEFAULT_LAN_PORT),
            "2001:db8::1"
        );
        assert_eq!(
            format_share_address(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)), 2345),
            "[2001:db8::1]:2345"
        );
    }
}
