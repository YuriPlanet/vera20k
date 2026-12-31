//! The dual-family socket pair of UDPInterfaceClass (`0x007B30B0`,
//! `0x007B3450`, `0x007B3AA0`): a wildcard bind opens an IPv4 and an IPv6
//! socket on the same port, while an explicit address binds its own family.
//! It queues raw datagrams and checks their four-byte UDP checksum.
//! LAN packets go straight to peers. Online packets go
//! through the client relay route (`RelayRoute`: the relay session, its
//! renewal, Leave retries, the absence release, the ordering inbox and peer
//! probes). Reliable queues and endpoint identity stay in `LanConnections`,
//! global messages in `GlobalChannel`.
//!
//! Global messages admit unknown sources; private messages require an admitted
//! peer roster. Residual: router/localhost rewriting, native self-source
//! filtering, spare sockets and platform socket-buffer tuning are not ported.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::VecDeque;
use std::io;
#[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
use std::net::UdpSocket;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use socket2::{Domain, Protocol, Socket, Type};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, Thread};
use std::time::Duration;

#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
#[path = "web_socket.rs"]
mod web_socket;
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
use web_socket::UdpSocket;

/// The compiled proxy origin: the built-in lobby's datagram and HTTPS adapters,
/// and a spawn launch that names no `[Relay] GatewayUrl`.
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
pub fn browser_proxy_url() -> &'static str {
    match option_env!("WS_PROXY_URL") {
        Some(origin) => origin,
        None => "wss://wss.vera20k.com",
    }
}

use vera20k_relay_protocol::{
    ABSENT_MS, ClientSession, HOP_HANDSHAKE_INTERVAL_MS, HOP_PING_INTERVAL_MS,
    HOP_READINESS_TIMEOUT_MS, LEAVE_ATTEMPTS, LEAVE_INTERVAL_MS, RelayError, ServerEvent,
};
pub use vera20k_relay_protocol::{
    CertificatePacing, MAX_PEERS as RELAY_MAX_PEERS, OrderingCertificate, Ticket as RelayTicket,
    WatchTicket as RelayWatchTicket,
};
use vera20k_relay_protocol::peer_endpoint as protocol_peer_endpoint;

/// The immutable virtual endpoint of one relay source, carried from the
/// transport into the reliable/global owners. Relay sources keep their
/// traditional IPv4 labels even when the physical relay socket uses IPv6.
pub fn relay_peer_endpoint(source: u8) -> Result<SocketAddr, RelayError> {
    protocol_peer_endpoint(source).map(SocketAddr::from)
}

/// The relay source for a virtual peer label, if it is one.
pub(super) fn relay_peer_source(endpoint: SocketAddr) -> Option<u8> {
    match endpoint {
        SocketAddr::V4(endpoint) => vera20k_relay_protocol::endpoint_peer(endpoint),
        SocketAddr::V6(_) => None,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    //Client regressions exercise the same authenticated server/codec owner.
    pub use vera20k_relay_protocol::{MAX_DATAGRAM, RelayServer, SecretKey, derive_packet_key};

    use super::{LanUdpTransport, RelayTicket};
    use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

    /// A relay on a loopback port that runs the relay's own code whenever its
    /// test serves it.
    pub struct ServedRelay {
        key: SecretKey,
        socket: UdpSocket,
        server: RelayServer,
        now: u64,
    }

    impl ServedRelay {
        pub fn new() -> Self {
            let key = SecretKey::new([42; 32]); //Local fixture key, never a deployment credential.
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            Self {
                server: RelayServer::new(key.clone(), 1),
                key,
                socket,
                now,
            }
        }

        /// Give `transport` a route here as player `source`.
        pub fn invite(&self, transport: &mut LanUdpTransport, source: u8) {
            let (ticket, key) = self.grant(source, 0);
            transport
                .enable_relay(self.socket.local_addr().unwrap(), &ticket, key, [55; 32])
                .unwrap();
        }

        /// Give player `source` a new key, as the lobby does during a match.
        pub fn renew(&self, transport: &mut LanUdpTransport, source: u8) {
            let (ticket, key) = self.grant(source, 1);
            transport
                .renew_relay(self.socket.local_addr().unwrap(), &ticket, key, [55; 32])
                .unwrap();
        }

        /// Player `source`'s ticket after so many `renewals`, and its packet key.
        /// The relay takes no ticket for more than 300 seconds.
        fn grant(&self, source: u8, renewals: u8) -> (Vec<u8>, [u8; 32]) {
            let ticket = RelayTicket {
                room: [11; 16],
                source,
                expires: self.now + 299 + u64::from(renewals),
                nonce: [16 * renewals + source + 1; 16],
                player: [source + 1; 16],
                generation: 1,
            }
            .sign(&self.key)
            .unwrap();
            let key = *derive_packet_key(&self.key, &ticket).expose_for_https();
            (ticket.to_vec(), key)
        }

        /// What has arrived, with no answer to it.
        pub fn hear(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
            settle_loopback();
            let mut heard = Vec::new();
            let mut bytes = [0; MAX_DATAGRAM + 1];
            loop {
                match self.socket.recv_from(&mut bytes) {
                    Ok((length, from)) => heard.push((from, bytes[..length].to_vec())),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) => panic!("fixture relay receive: {error}"),
                }
            }
            heard
        }

        /// Answer what has arrived. The players can read it once this returns.
        pub fn serve(&mut self) {
            for (from, bytes) in self.hear() {
                let SocketAddr::V4(from) = from else {
                    unreachable!()
                };
                for forwarded in self.server.process(from, &bytes, self.now).unwrap() {
                    self.socket
                        .send_to(&forwarded.bytes, forwarded.endpoint)
                        .unwrap();
                }
            }
            settle_loopback();
        }
    }

    impl Default for ServedRelay {
        fn default() -> Self {
            Self::new()
        }
    }

    /// Returns once every datagram this thread has already sent over loopback can be
    /// read. macOS delivers them on a kernel thread after `send_to` has returned, so a
    /// read straight after a send usually finds nothing yet. A step in a test's relay
    /// loop counts as 16 ms of match time but takes microseconds, so when a busy CI
    /// machine stalls that thread, a whole loop can pass before its packets land.
    /// Delivery keeps its order: once a datagram sent now comes back, the earlier ones
    /// have arrived.
    pub fn settle_loopback() {
        thread_local! {
            static PROBE: UdpSocket = {
                let probe = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                probe.connect(probe.local_addr().unwrap()).unwrap();
                // A debug build on a loaded CI machine can stall for many seconds.
                probe
                    .set_read_timeout(Some(std::time::Duration::from_secs(120)))
                    .unwrap();
                probe
            };
        }
        PROBE.with(|probe| {
            probe.send(&[0]).unwrap();
            // Only a wait: if the probe is ever lost, the step carries on without it.
            let _ = probe.recv(&mut [0]);
        });
    }
}

use super::global::{
    GLOBAL_HEADER_LEN, GlobalChannel, GlobalConfig, GlobalDestination, GlobalMessage,
    GlobalReceiveError, with_port_override,
};
use super::lan_messages::{SessionScope, ingame::LoadingProgressMessage};
use super::reliable::{LanConnections, ReceiveError, ReceivedMessage, udp_checksum};
use crate::util::time::Instant;

/// Receipt metadata belongs to the socket owner, before rendering or Logic
/// can delay consumption of the authenticated ordering event.
pub(super) struct ReceivedOrderEvent {
    pub event: vera20k_relay_protocol::OrderEvent,
    pub received_at: Instant,
    /// True on the final entry unpacked from one `PACK` datagram, so a
    /// catching-up watcher can count how many `PACK`s answered its `PULL`.
    pub pack_end: bool,
}

/// Original UDP port data at841F30/841F38. The alternate socket is a separate
/// receive path; it does not change the default destination port.
/// Default port of the LAN primary UDP socket (`0x841F30`).
pub const DEFAULT_LAN_PORT: u16 = 1234;
pub const DEFAULT_ALTERNATE_PORT: u16 = 1236;
/// Virtual IPv4 subnet reserved for pluggable Wasm `[NetTransport]` peers.
pub const VIRTUAL_NET_PREFIX_A: u8 = 10;
pub const VIRTUAL_NET_PREFIX_B: u8 = 200;

/// This IPv4 range belongs to the virtual route only while a bridge is attached.
pub fn is_virtual_net_addr(addr: SocketAddr) -> bool {
    matches!(
        addr,
        SocketAddr::V4(v4)
            if v4.ip().octets()[0] == VIRTUAL_NET_PREFIX_A
                && v4.ip().octets()[1] == VIRTUAL_NET_PREFIX_B
    )
}

/// One raw VERA20K datagram traversing a pluggable Wasm network transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualPacket {
    pub peer: Ipv4Addr,
    pub src_port: u16,
    pub dst_port: u16,
    pub payload: Vec<u8>,
}

/// Non-blocking datagram I/O interface bridging `UdpIo` directly with a
/// pluggable Wasm network transport worker (`10.200.0.0/16`).
pub trait VirtualTransportIo: Send + Sync + std::fmt::Debug {
    fn try_send(&self, packet: VirtualPacket) -> io::Result<()>;
    fn try_recv(&self) -> Option<VirtualPacket>;
}

/// Non-blocking channel pair bridging `UdpIo` with a `net.wasm` transport worker.
pub struct VirtualTransportBridge {
    pub outbound: std::sync::mpsc::SyncSender<VirtualPacket>,
    pub inbound: Mutex<std::sync::mpsc::Receiver<VirtualPacket>>,
}

impl std::fmt::Debug for VirtualTransportBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VirtualTransportBridge").finish_non_exhaustive()
    }
}

impl VirtualTransportIo for VirtualTransportBridge {
    fn try_send(&self, packet: VirtualPacket) -> io::Result<()> {
        match self.outbound.try_send(packet) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                Err(io::Error::from(io::ErrorKind::WouldBlock))
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                Err(io::Error::from(io::ErrorKind::ConnectionAborted))
            }
        }
    }

    fn try_recv(&self) -> Option<VirtualPacket> {
        self.inbound.lock().ok()?.try_recv().ok()
    }
}
/// Original recvfrom7B3EDD supplies a640-byte datagram buffer.
pub const UDP_DATAGRAM_CAPACITY: usize = 640;
// A relay must carry every datagram the send queue admits.
const _: () = assert!(UDP_DATAGRAM_CAPACITY <= vera20k_relay_protocol::MAX_PAYLOAD);
pub(super) const CHECKSUM_LEN: usize = 4;
// VERA physical scheduling only: leave the guard between bounded receive
// passes, even when peers continuously replenish the socket. No extra inbox.
const IO_PUMP_RECEIVE_BUDGET: usize = 256;
const IO_PUMP_INTERVAL: Duration = Duration::from_millis(6);
// VERA-only match boundary, outside the native checksum/connection codec: the
// magic and the encoded `SessionScope` come before the checksum.
// Scope admission precedes every global/private ACK, sequence and receive cache.
pub(super) const LAN_SCOPE_MAGIC: &[u8; 4] = b"VLS\x01";
pub(super) const LAN_SCOPE_HEADER_LEN: usize = LAN_SCOPE_MAGIC.len() + SessionScope::LEN;
// The relay session's cadences (`vera20k_relay_protocol`) in 16 ms wall
// buckets. Explicit Leave is resent until the relay acknowledges it. A relay
// that answers none of `LEAVE_ATTEMPTS` (about a minute) is gone or
// unreachable: release the route rather than block every later online
// admission. The relay then treats the place as a lost connection, and the
// next match's newer generation supersedes it (services/relay/README.md).
const RELAY_LEAVE_TICKS: u32 = (LEAVE_INTERVAL_MS / 16) as u32;
// A player whose match cannot begin first tells the other players
// (`abandon_start`). Nobody confirms that, and the relay forwards nothing once
// it has the Leave, which can overtake a message sent beside it. So these
// copies go out one by one before the first Leave: a connection that loses one
// packet in five each way loses a third of them.
const RELAY_FAREWELL_COPIES: u16 = 4;
const RELAY_FAREWELL_TICKS: u32 = RELAY_LEAVE_TICKS / RELAY_FAREWELL_COPIES as u32;
// Its Leaves end after five seconds: its next match waits for the end of them.
const RELAY_FAREWELL_LEAVES: u16 = 19;
const RELAY_PING_TICKS: u32 = (HOP_PING_INTERVAL_MS / 16) as u32;
const RELAY_HANDSHAKE_TICKS: u32 = (HOP_HANDSHAKE_INTERVAL_MS / 16) as u32;
const RELAY_READINESS_TICKS: u32 = (HOP_READINESS_TIMEOUT_MS / 16) as u32;
// Whole buckets, so these ticks and the netsim's 16 ms bucket clock agree.
const _: () = assert!(
    LEAVE_INTERVAL_MS % 16 == 0
        && HOP_PING_INTERVAL_MS % 16 == 0
        && HOP_HANDSHAKE_INTERVAL_MS % 16 == 0
        && HOP_READINESS_TIMEOUT_MS % 16 == 0
);
// The relay retires a started player it has not heard for `ABSENT_MS`
// (`retire_absent`, services/relay-protocol/src/sequenced.rs), and drops a
// lapsed ticket unanswered, so nothing tells a game that its place is gone.
// A route that has heard nothing for that long and 15 seconds more is
// released, in 16 ms service buckets: the relay counts from this game's last
// packet and the game from the relay's last answer.
const RELAY_ABSENT_TICKS: i32 = ((ABSENT_MS + 15_000) / 16) as i32;
// VERA: the I/O worker answers for a game thread held up by a long frame or
// a loading step, but not for one that is gone. Once the game thread has not
// called `service` for 60 seconds, in 16 ms worker buckets, the worker leaves
// a live relay route alone, so the relay hears the silence a closed game
// leaves ("not responding" after 10 more seconds, removal after `ABSENT_MS`).
// Ordinary frames and loading steps service far more often; a frozen loader
// is still dropped by the relay no sooner than 60 seconds after this.
const GAME_STALL_TICKS: i32 = (60_000 / 16) as i32;
// Set once a panic ends the game (`stop_io_after_crash`).
static GAME_CRASHED: AtomicBool = AtomicBool::new(false);

/// The game is ending with a panic: from now on no I/O worker sends or
/// receives for it. The crash box can stay up for as long as nobody clicks
/// it; until then the relay and LAN peers hear the silence of a closed game.
/// No Leave goes out, so the launcher can still resume the match.
pub fn stop_io_after_crash() {
    GAME_CRASHED.store(true, Ordering::Release);
}

/// One admitted route progresses from the existing global loading channel to
/// private gameplay. Loading peers may finish on different service passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LanScopeState {
    Prepared(SessionScope),
    ContinuationLoading(SessionScope),
    Active(SessionScope),
}

impl LanScopeState {
    fn scope(self) -> SessionScope {
        match self {
            Self::Prepared(scope) | Self::ContinuationLoading(scope) | Self::Active(scope) => scope,
        }
    }

    fn outgoing(self) -> Option<SessionScope> {
        match self {
            Self::Prepared(_) => None,
            Self::ContinuationLoading(scope) | Self::Active(scope) => Some(scope),
        }
    }
}

#[derive(Debug)]
struct RetiredLanReceipts {
    scope: SessionScope,
    received: Vec<GlobalMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UdpBindConfig {
    pub primary: SocketAddr,
    pub alternate: SocketAddr,
}

impl Default for UdpBindConfig {
    fn default() -> Self {
        Self {
            primary: SocketAddr::from((Ipv4Addr::UNSPECIFIED, DEFAULT_LAN_PORT)),
            alternate: SocketAddr::from((Ipv4Addr::UNSPECIFIED, DEFAULT_ALTERNATE_PORT)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddressFamily {
    V4,
    V6,
}

impl AddressFamily {
    fn of(address: SocketAddr) -> Self {
        match address {
            SocketAddr::V4(_) => Self::V4,
            SocketAddr::V6(_) => Self::V6,
        }
    }
}

/// One logical UDP channel. An unspecified bind address listens on both
/// families at the same port; an explicit address binds only its own family.
#[derive(Debug)]
struct SocketSet {
    // The requested family comes first when available.
    sockets: Vec<(AddressFamily, UdpSocket)>,
    virtual_bridge: Option<Arc<dyn VirtualTransportIo>>,
}

impl SocketSet {
    #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
    fn bind(address: SocketAddr, channel: &'static str) -> io::Result<Self> {
        Self::bind_with(address, channel, bind_udp_socket)
    }

    #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
    fn bind_with(
        address: SocketAddr,
        channel: &'static str,
        mut bind: impl FnMut(SocketAddr) -> io::Result<UdpSocket>,
    ) -> io::Result<Self> {
        let family = AddressFamily::of(address);
        let single = |addr, socket| Self {
            sockets: vec![(AddressFamily::of(addr), socket)],
            virtual_bridge: None,
        };
        if !address.ip().is_unspecified() {
            return Ok(single(address, bind(address)?));
        }
        let other = |port| match family {
            AddressFamily::V4 => SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
            AddressFamily::V6 => SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
        };
        // The OS chooses an ephemeral port from one family. Another process
        // may already own that number in the other family.
        let mut retries = if address.port() == 0 { 7 } else { 0 };
        loop {
            let primary = match bind(address) {
                Ok(socket) => socket,
                Err(error) if family_unavailable(&error) => {
                    log::debug!("LAN {channel}: {family:?} socket unavailable: {error}");
                    let fallback = other(address.port());
                    return Ok(single(fallback, bind(fallback)?));
                }
                Err(error) => return Err(error),
            };
            let companion = other(primary.local_addr()?.port());
            match bind(companion) {
                Ok(socket) => {
                    return Ok(Self {
                        sockets: vec![(family, primary), (AddressFamily::of(companion), socket)],
                        virtual_bridge: None,
                    });
                }
                Err(error) if family_unavailable(&error) => {
                    log::debug!("LAN {channel}: companion socket unavailable: {error}");
                    return Ok(single(address, primary));
                }
                Err(error) if retries > 0 && error.kind() == io::ErrorKind::AddrInUse => {
                    retries -= 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    fn bind(address: SocketAddr, channel: &'static str) -> io::Result<Self> {
        let socket = UdpSocket::bind(address, channel)?;
        Ok(Self {
            sockets: vec![(AddressFamily::V4, socket)],
            virtual_bridge: None,
        })
    }

    fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        for (_, socket) in &self.sockets {
            socket.set_nonblocking(enabled)?;
        }
        Ok(())
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.sockets[0].1.local_addr()
    }

    fn set_broadcast(&self, enabled: bool) -> io::Result<()> {
        for (family, socket) in &self.sockets {
            if *family == AddressFamily::V4 {
                socket.set_broadcast(enabled)?;
            }
        }
        Ok(())
    }

    fn socket_for(&self, endpoint: SocketAddr) -> io::Result<&UdpSocket> {
        let family = AddressFamily::of(endpoint);
        self.sockets
            .iter()
            .find(|(candidate, _)| *candidate == family)
            .map(|(_, socket)| socket)
            .or_else(|| self.fallback_socket())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    format!("no {family:?} UDP socket is bound for this channel"),
                )
            })
    }

    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    fn fallback_socket(&self) -> Option<&UdpSocket> {
        // The browser WebSocket transport is family-agnostic; only relay
        // addresses ever reach its relay check.
        self.sockets.first().map(|(_, socket)| socket)
    }

    #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
    fn fallback_socket(&self) -> Option<&UdpSocket> {
        None
    }

    fn virtual_route(&self, endpoint: SocketAddr) -> Option<&dyn VirtualTransportIo> {
        self.virtual_bridge.as_deref().filter(|_| is_virtual_net_addr(endpoint))
    }

    fn send_to(&self, bytes: &[u8], endpoint: SocketAddr) -> io::Result<usize> {
        if let Some(bridge) = self.virtual_route(endpoint) {
            let SocketAddr::V4(v4) = endpoint else {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            };
            let src_port = self
                .local_addr()
                .map(|addr| addr.port())
                .unwrap_or(DEFAULT_LAN_PORT);
            let packet = VirtualPacket {
                peer: *v4.ip(),
                src_port,
                dst_port: v4.port(),
                payload: bytes.to_vec(),
            };
            bridge.try_send(packet)?;
            return Ok(bytes.len());
        }
        self.socket_for(endpoint)?.send_to(bytes, endpoint)
    }

    fn take_error_for(&self, endpoint: SocketAddr) -> io::Result<Option<io::Error>> {
        if self.virtual_route(endpoint).is_some() {
            return Ok(None);
        }
        match self.socket_for(endpoint) {
            Ok(socket) => socket.take_error(),
            Err(_) => Ok(None),
        }
    }

    /// Reserve a share for each family under load. When the companion
    /// is idle, let the first socket use the rest of the channel budget.
    fn drain_ready(&self, budget: usize, mut drain: impl FnMut(&UdpSocket, usize) -> usize) {
        let first = &self.sockets[0].1;
        let Some((_, second)) = self.sockets.get(1) else {
            drain(first, budget);
            return;
        };
        let share = budget.div_ceil(2);
        let used = drain(first, share);
        let left = budget.saturating_sub(used);
        let remaining = left.saturating_sub(drain(second, left));
        if used == share && remaining != 0 {
            drain(first, remaining);
        }
    }

    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    fn take_route_change(&self) -> bool {
        self.sockets
            .iter()
            .any(|(_, socket)| socket.take_route_change())
    }

    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    fn set_relay(&mut self, endpoint: SocketAddr, gateway: &str) -> io::Result<()> {
        for (_, socket) in &mut self.sockets {
            socket.set_relay(endpoint, gateway)?;
        }
        Ok(())
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn bind_udp_socket(address: SocketAddr) -> io::Result<UdpSocket> {
    match address {
        SocketAddr::V4(_) => UdpSocket::bind(address),
        SocketAddr::V6(_) => {
            let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
            socket.set_only_v6(true)?;
            let sock_addr: socket2::SockAddr = address.into();
            socket.bind(&sock_addr)?;
            Ok(socket.into())
        }
    }
}

/// Single-player browser builds keep the std socket stub but have no socket2.
#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    not(feature = "wasm-net")
))]
fn bind_udp_socket(address: SocketAddr) -> io::Result<UdpSocket> {
    UdpSocket::bind(address)
}

/// Whether a companion bind error means the OS does not offer that family,
/// rather than a real socket failure on a family the host does offer.
fn family_unavailable(error: &io::Error) -> bool {
    if matches!(
        error.kind(),
        io::ErrorKind::AddrNotAvailable | io::ErrorKind::Unsupported
    ) {
        return true;
    }
    let raw = error.raw_os_error();
    if cfg!(windows) {
        matches!(raw, Some(10047 | 10049)) // WSAEAFNOSUPPORT / WSAEADDRNOTAVAIL
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        matches!(raw, Some(47 | 49)) // EAFNOSUPPORT / EADDRNOTAVAIL
    } else {
        matches!(raw, Some(97 | 99))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdpChannel {
    Primary,
    Alternate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdpIoOperation {
    Send,
    Receive,
}

#[derive(Debug)]
pub struct UdpIoFailure {
    pub channel: UdpChannel,
    pub operation: UdpIoOperation,
    pub error: io::Error,
}

/// Facts from one nonblocking service pass. Malformed/unknown packets are
/// discarded without growing a diagnostic queue. The session's wait/recovery
/// owner decides what to do with I/O and retry diagnostics. Native interface
/// virtual+0x24 (7B25E0) clears SO_ERROR; it does not close the socket. A dropped
/// WouldBlock send remains owned by the reliable queue and may be retried there.
#[derive(Debug, Default)]
pub struct UdpServiceReport {
    pub received_datagrams: usize,
    pub sent_datagrams: usize,
    pub malformed_datagrams: usize,
    pub rejected_connections: usize,
    pub last_rejection: Option<ReceiveError>,
    pub rejected_global: usize,
    pub last_global_rejection: Option<GlobalReceiveError>,
    pub discarded_global_sends: usize,
    pub send_would_block: usize,
    pub failed_peer: Option<i32>,
    pub first_io_error: Option<UdpIoFailure>,
}

impl UdpServiceReport {
    /// Manager541820 fails its service result on discarded global sends or
    /// a failed private peer. I/O diagnostics have their separate consumers.
    pub fn delivery_failed(&self) -> bool {
        self.discarded_global_sends != 0 || self.failed_peer.is_some()
    }

    /// Same first-I/O-error/last-rejection policy for worker passes and a live poll.
    pub(crate) fn accumulate(&mut self, next: Self) {
        self.received_datagrams += next.received_datagrams;
        self.sent_datagrams += next.sent_datagrams;
        self.malformed_datagrams += next.malformed_datagrams;
        self.rejected_connections += next.rejected_connections;
        self.rejected_global += next.rejected_global;
        self.discarded_global_sends += next.discarded_global_sends;
        self.send_would_block += next.send_would_block;
        if next.last_rejection.is_some() {
            self.last_rejection = next.last_rejection;
        }
        if next.last_global_rejection.is_some() {
            self.last_global_rejection = next.last_global_rejection;
        }
        if next.failed_peer.is_some() {
            self.failed_peer = next.failed_peer;
        }
        if self.first_io_error.is_none() {
            self.first_io_error = next.first_io_error;
        }
    }
}

/// The global queue and its pending service failure read under one I/O-owner
/// lock, for the LAN setup drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalTransportObservation {
    pub queued_sends: usize,
    pub response_time: u32,
    pub pending_delivery_failure: bool,
}

#[derive(Debug)]
struct PendingDatagram {
    endpoint: SocketAddr,
    bytes: [u8; UDP_DATAGRAM_CAPACITY],
    length: usize,
    failed_attempts: u8,
}

// VERA adaptation: native retains a failing head forever (7B3D8B..7B3DB0) and
// grows without a cap (7B20E0). One unreachable destination, such as a dead
// peer or a forged source an ACK answers, would then stall every later send.
// A head is retired like WouldBlock after this many failed attempts.
const MAX_HEAD_ATTEMPTS: u8 = 8;
// Twice native7B20E0's 128 pooled slots; past this a new raw attempt is
// retired like WouldBlock, and its reliable owner may retry it.
const MAX_PENDING_DATAGRAMS: usize = 256;

/// Winsock7B23B0/UDP7B3AA0 owns attempts independently of reliable messages.
/// Only this FIFO owns retained wire bytes.
#[derive(Debug, Default)]
struct UdpSendQueue {
    pending: VecDeque<PendingDatagram>,
}

impl UdpSendQueue {
    fn send(
        &mut self,
        mut endpoint: SocketAddr,
        frame: &[u8],
        lan_scope: Option<SessionScope>,
        channel: UdpChannel,
        report: &mut UdpServiceReport,
        send: &mut impl FnMut(&[u8], SocketAddr) -> io::Result<usize>,
    ) {
        let scope_len = if lan_scope.is_some() {
            LAN_SCOPE_HEADER_LEN
        } else {
            0
        };
        if frame.len() > UDP_DATAGRAM_CAPACITY - CHECKSUM_LEN - scope_len {
            record_io_error(
                report,
                channel,
                UdpIoOperation::Send,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "connection frame exceeds UDP datagram capacity",
                ),
            );
            return;
        }
        //7B3C5B..7B3C75 substitutes1234 only for a zero destination port.
        if channel == UdpChannel::Primary && endpoint.port() == 0 {
            endpoint.set_port(DEFAULT_LAN_PORT);
        }
        let mut bytes = [0; UDP_DATAGRAM_CAPACITY];
        if let Some(scope) = lan_scope {
            bytes[..LAN_SCOPE_MAGIC.len()].copy_from_slice(LAN_SCOPE_MAGIC);
            bytes[LAN_SCOPE_MAGIC.len()..LAN_SCOPE_HEADER_LEN].copy_from_slice(&scope.encode());
        }
        bytes[scope_len..scope_len + CHECKSUM_LEN]
            .copy_from_slice(&udp_checksum(frame).to_le_bytes());
        bytes[scope_len + CHECKSUM_LEN..scope_len + CHECKSUM_LEN + frame.len()]
            .copy_from_slice(frame);
        if self.pending.len() < MAX_PENDING_DATAGRAMS {
            self.pending.push_back(PendingDatagram {
                endpoint,
                bytes,
                length: scope_len + CHECKSUM_LEN + frame.len(),
                failed_attempts: 0,
            });
        } else {
            report.send_would_block += 1;
        }
        //7B24A6..7B24B9 synchronously dispatches one write callback. An older
        //retained head is attempted first; the newly admitted block can wait.
        self.service(channel, report, send);
    }

    fn service(
        &mut self,
        channel: UdpChannel,
        report: &mut UdpServiceReport,
        send: &mut impl FnMut(&[u8], SocketAddr) -> io::Result<usize>,
    ) {
        let Some(head) = self.pending.front_mut() else {
            return;
        };
        //Each native FD_WRITE callback7B3BA8..7B3EB8 attempts one head only.
        //Every non--1 result retires it, without checking the returned length.
        match send(&head.bytes[..head.length], head.endpoint) {
            Ok(_) => {
                self.pending.pop_front();
                report.sent_datagrams += 1;
            }
            //7B3D7F..7B3DFB also retires WSAEWOULDBLOCK. Reliable messages
            //remain in their separate owner until an ACK or failure.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                self.pending.pop_front();
                report.send_would_block += 1;
            }
            //7B3D8B..7B3DB0 keeps the exact head for every other error,
            //including Interrupted. No later datagram overtakes it until it
            //exhausts its attempts.
            Err(error) => {
                record_io_error(report, channel, UdpIoOperation::Send, error);
                head.failed_attempts += 1;
                if head.failed_attempts == MAX_HEAD_ATTEMPTS {
                    self.pending.pop_front();
                    report.send_would_block += 1;
                }
            }
        }
    }
}

/// Owns one socket pair and its reliable/global/relay state through lobby,
/// loading and gameplay. The optional physical I/O worker moves with this value;
/// application decoding and simulation admission remain on the calling thread.
pub struct LanUdpTransport {
    io: Arc<Mutex<UdpIo>>,
    pump: Option<IoPump>,
}

#[derive(Debug)]
struct UdpIo {
    primary: SocketSet,
    alternate: SocketSet,
    primary_send: UdpSendQueue,
    alternate_send: UdpSendQueue,
    connections: LanConnections,
    global: GlobalChannel,
    broadcast_targets: Vec<SocketAddr>,
    relay: Option<RelayRoute>,
    // The last route was released for silence (`RELAY_ABSENT_TICKS`).
    relay_absent: bool,
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    relay_gateway: Option<String>,
    lan_scope: Option<LanScopeState>,
    retired_lan_receipts: Option<RetiredLanReceipts>,
    pending_report: UdpServiceReport,
    // App play runs the IO pump: the relay session then times datagrams to
    // the millisecond. Manual-clock consumers time them by `service`.
    precise_relay_clock: bool,
    // The game thread's last `service`, on the worker's clock when it runs
    // one (`GAME_STALL_TICKS`).
    game_serviced: u32,
}

struct IoPump {
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
    wall_bucket: fn() -> u32,
}

/// A short read of the existing I/O owner. Do not hold this guard across a
/// second transport access, application callback, JSON construction or file I/O.
pub struct UdpReadGuard<'a, T> {
    io: MutexGuard<'a, UdpIo>,
    project: fn(&UdpIo) -> &T,
}

impl<T> Deref for UdpReadGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        (self.project)(&self.io)
    }
}

/// Mutates the same owner and wakes its worker after releasing the guard.
pub struct UdpWriteGuard<'a, T> {
    io: Option<MutexGuard<'a, UdpIo>>,
    project: fn(&UdpIo) -> &T,
    project_mut: fn(&mut UdpIo) -> &mut T,
    wake: Option<Thread>,
}

impl<T> Deref for UdpWriteGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        (self.project)(self.io.as_ref().expect("live I/O guard"))
    }
}

impl<T> DerefMut for UdpWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        (self.project_mut)(self.io.as_mut().expect("live I/O guard"))
    }
}

impl<T> Drop for UdpWriteGuard<'_, T> {
    fn drop(&mut self) {
        drop(self.io.take());
        if let Some(wake) = &self.wake {
            wake.unpark();
        }
    }
}

impl std::fmt::Debug for LanUdpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let io = self.lock();
        f.debug_struct("LanUdpTransport")
            .field("primary", &io.primary.local_addr())
            .field("alternate", &io.alternate.local_addr())
            .field("background_io", &self.pump.is_some())
            .finish_non_exhaustive()
    }
}

impl LanUdpTransport {
    /// Bind remains synchronous for explicit/manual-clock core consumers.
    pub fn bind(config: UdpBindConfig, connections: LanConnections) -> io::Result<Self> {
        Ok(Self {
            io: Arc::new(Mutex::new(UdpIo::bind(config, connections)?)),
            pump: None,
        })
    }

    /// VERA scheduling adaptation, not a native background-thread claim.
    /// UDPInterface7B3AA0 services Windows read/write notifications on its
    /// caller; this worker preserves its queues/ACK/retry bodies during long
    /// Logic/render/capture work. The App injects its existing native wall
    /// bucket function, and only this worker samples it after taking the lock.
    /// Thread creation is fallible; failure leaves a synchronous transport.
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    pub fn start_io_pump(&mut self, _: fn() -> u32) -> io::Result<()> {
        // Browser callbacks only queue raw datagrams; App services the same
        // protocol owner after returning to the event loop.
        self.lock().use_precise_relay_clock();
        Ok(())
    }

    #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
    pub fn start_io_pump(&mut self, wall_bucket: fn() -> u32) -> io::Result<()> {
        if self.pump.is_some() {
            self.check_worker();
            return Ok(());
        }
        {
            let mut io = self.lock();
            io.pending_report = UdpServiceReport::default();
            io.use_precise_relay_clock();
            io.game_serviced = wall_bucket();
        }
        let io = Arc::clone(&self.io);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("vera20k-udp-io".into())
            .spawn(move || {
                while !worker_stop.load(Ordering::Acquire) {
                    {
                        // Poisoned here means the game thread panicked with
                        // the lock held: the game is already ending.
                        let mut io = io.lock().expect("UDP I/O owner poisoned");
                        if worker_stop.load(Ordering::Acquire) {
                            break;
                        }
                        // Sampling before lock acquisition could time packets
                        // with a stale frame-start sample after contention.
                        io.background_pass(wall_bucket(), GAME_CRASHED.load(Ordering::Acquire));
                    }
                    // Scheduling request only; spurious/late wakes still
                    // recheck stop and resample the clock on the next pass.
                    thread::park_timeout(IO_PUMP_INTERVAL);
                }
            })?;
        self.pump = Some(IoPump {
            stop,
            worker,
            wall_bucket,
        });
        Ok(())
    }

    fn stop_io_pump(&mut self) {
        if let Some(pump) = self.pump.take() {
            pump.stop.store(true, Ordering::Release);
            pump.worker.thread().unpark();
            // Never join under the I/O mutex. The worker holds the only other
            // Arc and exits before the exact socket pair can be closed.
            if let Err(panic) = pump.worker.join() {
                if !thread::panicking() {
                    std::panic::resume_unwind(panic);
                }
            }
        }
    }

    /// A worker pass that panicked ends the game: this assert, the poisoned
    /// lock below and the re-raise in `stop_io_pump` are deliberate. With a
    /// worker, `UdpIo::service` runs on it alone, and only that marks the
    /// relay absent, retries a Leave and releases a retirement. A transport
    /// that outlived a failed pass would leave a relay match on Reconnecting
    /// with no end, keep its place in the room looking alive to the relay
    /// (the game thread still sends), and hold every later online admission
    /// behind a retirement nothing services. Turning the failure into a lost
    /// connection needs that close path to run without the worker first;
    /// until then the crash is the outcome that ends cleanly for the room.
    fn check_worker(&self) {
        if let Some(pump) = &self.pump {
            assert!(
                !pump.worker.is_finished(),
                "UDP I/O worker stopped unexpectedly"
            );
        }
    }

    fn lock(&self) -> MutexGuard<'_, UdpIo> {
        self.check_worker();
        self.io
            .lock()
            .expect("a thread panicked while holding the UDP I/O lock (see check_worker)")
    }

    fn wake(&self) {
        if let Some(pump) = &self.pump {
            pump.worker.thread().unpark();
        }
    }

    fn read<T>(&self, project: fn(&UdpIo) -> &T) -> UdpReadGuard<'_, T> {
        UdpReadGuard {
            io: self.lock(),
            project,
        }
    }

    fn write<T>(
        &mut self,
        project: fn(&UdpIo) -> &T,
        project_mut: fn(&mut UdpIo) -> &mut T,
    ) -> UdpWriteGuard<'_, T> {
        UdpWriteGuard {
            io: Some(self.lock()),
            project,
            project_mut,
            wake: self.pump.as_ref().map(|pump| pump.worker.thread().clone()),
        }
    }

    pub fn connections(&self) -> UdpReadGuard<'_, LanConnections> {
        self.read(|io| &io.connections)
    }

    pub fn connections_mut(&mut self) -> UdpWriteGuard<'_, LanConnections> {
        self.write(|io| &io.connections, |io| &mut io.connections)
    }

    pub fn global(&self) -> UdpReadGuard<'_, GlobalChannel> {
        self.read(|io| &io.global)
    }

    pub fn global_mut(&mut self) -> UdpWriteGuard<'_, GlobalChannel> {
        self.write(|io| &io.global, |io| &mut io.global)
    }

    /// The primary UDP socket's bound local port, if available.
    pub fn primary_port(&self) -> Option<u16> {
        self.lock()
            .primary
            .local_addr()
            .ok()
            .map(|addr| addr.port())
    }

    pub fn has_virtual_bridge(&self) -> bool {
        self.lock().primary.virtual_bridge.is_some()
    }

    /// Attach a pluggable Wasm `[NetTransport]` virtual bridge (`10.200.0.0/16`).
    pub fn attach_virtual_bridge(&mut self, bridge: Arc<dyn VirtualTransportIo>) {
        let mut io = self.lock();
        io.retire_virtual_route();
        io.primary.virtual_bridge = Some(Arc::clone(&bridge));
        io.alternate.virtual_bridge = Some(bridge);
    }

    /// Detach any pluggable Wasm `[NetTransport]` virtual bridge.
    pub fn detach_virtual_bridge(&mut self) {
        let mut io = self.lock();
        if io.primary.virtual_bridge.is_none() {
            return;
        }
        io.retire_virtual_route();
        io.primary.virtual_bridge = None;
        io.alternate.virtual_bridge = None;
    }

    /// Send a last notification on the current LAN scope or relay route
    /// before its owner resets the match. Unlike waking the I/O worker, this
    /// returns after each socket write has been attempted.
    pub fn send_terminal_global(
        &mut self,
        payload: &[u8],
        recipients: &[SocketAddr],
    ) -> io::Result<()> {
        let io = &mut *self.lock();
        let frame = io.global.terminal_frame(payload).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal global payload is too long",
            )
        })?;
        let mut report = UdpServiceReport::default();
        for &endpoint in recipients {
            // This scope is closing. Pending traffic and a failed write to
            // one peer must not delay the last notification to another peer.
            send_frame(
                &io.primary,
                &mut io.relay,
                io.lan_scope.and_then(LanScopeState::outgoing),
                UdpChannel::Primary,
                &mut UdpSendQueue::default(),
                endpoint,
                &frame,
                &mut report,
            );
        }
        if report.sent_datagrams == recipients.len() {
            Ok(())
        } else {
            Err(report
                .first_io_error
                .map_or_else(|| io::ErrorKind::WouldBlock.into(), |failure| failure.error))
        }
    }

    /// Keep a terminal queue change paired with its service result even when
    /// the physical worker runs between the App's poll and admission decision.
    /// Leave the report for its ordinary consumer; this snapshot consumes none.
    pub fn global_observation(&self) -> GlobalTransportObservation {
        let io = self.lock();
        GlobalTransportObservation {
            queued_sends: io.global.queued_send_count(),
            response_time: io.global.mean_response_time(),
            pending_delivery_failure: io.pending_report.delivery_failed(),
        }
    }

    pub fn prepare_lan_scope(&mut self, scope: SessionScope) -> io::Result<()> {
        self.lock().prepare_lan_scope(scope)
    }

    pub fn set_lan_scope(&mut self, scope: SessionScope) -> io::Result<()> {
        self.lock().set_lan_scope(scope)
    }

    /// Start an admitted authored stage on a fresh datagram revision. Only
    /// exact final handoff receipts can elicit an ACK from the previous scope.
    pub fn advance_lan_stage_scope(
        &mut self,
        scope: SessionScope,
        receipts: Vec<GlobalMessage>,
    ) -> io::Result<SessionScope> {
        let mut io = self.lock();
        if io.lan_scope != Some(LanScopeState::Active(scope)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "LAN stage handoff has no matching active scope",
            ));
        }
        let revision = scope.revision.checked_add(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "LAN stage revision exhausted")
        })?;
        let next = SessionScope { revision, ..scope };
        io.reset_session();
        io.lan_scope = Some(LanScopeState::ContinuationLoading(next));
        if !receipts.is_empty() {
            io.retired_lan_receipts = Some(RetiredLanReceipts {
                scope,
                received: receipts,
            });
        }
        Ok(next)
    }

    pub fn lan_scope(&self) -> Option<SessionScope> {
        self.lock().lan_scope()
    }

    pub fn clear_lan_scope(&mut self) {
        self.lock().clear_lan_scope();
    }

    pub fn enable_relay(
        &mut self,
        address: SocketAddr,
        ticket: &[u8],
        packet_key: [u8; 32],
        payload_key: [u8; 32],
    ) -> io::Result<()> {
        let result = self
            .lock()
            .enable_relay(address, ticket, packet_key, payload_key);
        self.wake();
        result
    }

    /// The WebSocket gateway of a browser relay session, from `[Relay] GatewayUrl`;
    /// set before `enable_relay`. Desktop relay traffic is direct UDP and has none.
    pub fn set_relay_gateway(&mut self, origin: Option<String>) {
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        {
            self.lock().relay_gateway = origin;
        }
        #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
        let _ = origin;
    }

    pub fn relay_ready(&self) -> bool {
        self.lock().relay_ready()
    }

    /// Recheck an apparently established route when Ready has stopped
    /// getting a status. Leave a handshake or renewal already in flight alone.
    pub(super) fn retry_relay_start(&mut self) {
        let mut io = self.lock();
        if let Some(route) = active_relay(&mut io.relay)
            && route.session.is_ready()
            && route.renewing.is_none()
        {
            route.session.forget_readiness();
            route.last_probe = None;
        }
    }

    pub fn relay_source(&self) -> Option<u8> {
        self.lock().relay_source()
    }
    pub fn relay_expires(&self) -> Option<u64> {
        self.lock().relay_expires()
    }
    /// A watcher's route (relay README "Watchers"): how far behind the
    /// players its relay holds the stream. `None` for a player's route.
    pub fn relay_watch_delay(&self) -> Option<u32> {
        self.lock()
            .relay
            .as_ref()
            .and_then(|route| route.session.watch_delay_seconds())
    }
    /// The relay answered nothing for longer than it keeps a silent player's
    /// place, so the route was released: its match cannot be returned to.
    pub fn relay_absent(&self) -> bool {
        self.lock().relay_absent
    }

    /// HTTPS admission supplies a lobby-signed immutable match clock/roster.
    /// The UDP owner retains only this transport capability, never simulation.
    pub fn set_ordering_certificate(&mut self, certificate: Vec<u8>) -> io::Result<()> {
        let mut io = self.lock();
        let route =
            active_relay(&mut io.relay).ok_or_else(|| io::Error::other("no relay route"))?;
        route
            .session
            .admit_certificate(&certificate)
            .map_err(relay_io_error)?;
        route.ordering_certificate = Some(certificate);
        Ok(())
    }

    /// A federated match's lobby relay roster, carried in every admission of
    /// this route. Set it before the pump answers the first challenge.
    pub fn set_federation_roster(&mut self, roster: &[u8]) -> io::Result<()> {
        let mut io = self.lock();
        let route =
            active_relay(&mut io.relay).ok_or_else(|| io::Error::other("no relay route"))?;
        route.session.set_federation(roster).map_err(relay_io_error)
    }

    /// Whether the relay starts the others without this game when it cannot
    /// hear it, and keeps its place as during play (relay README "Missing
    /// players"): one relay does with three or more players. Linked relays and
    /// two players start together or not at all.
    pub fn relay_keeps_place(&self) -> bool {
        let io = self.lock();
        io.relay.as_ref().is_some_and(|route| {
            let players = route
                .ordering_certificate
                .as_deref()
                .and_then(|bytes| OrderingCertificate::parse(bytes).ok())
                .map_or(0, |certificate| certificate.sources_mask.count_ones());
            players > 2
                && !route.session.is_federated()
                && route.session.watch_delay_seconds().is_none()
        })
    }

    pub fn ordering_certificate(&self) -> Option<Vec<u8>> {
        self.lock().relay.as_ref()?.ordering_certificate.clone()
    }

    /// READY_REQUEST, resent by the caller until the start (spec §6.0).
    pub fn configure_ordering(&mut self, agreement: [u8; 32]) -> io::Result<()> {
        self.send_ordering(|route, now_ms| {
            let cert = route
                .ordering_certificate
                .as_ref()
                .ok_or(RelayError::Unregistered)?;
            route
                .session
                .configure_ordering_at(cert, agreement, now_ms, &mut route.encoded)
        })
    }

    /// A watcher's Ready, resent by the caller until the start (relay README
    /// "Watchers"); see `ClientSession::configure_watch_at`.
    pub(super) fn configure_watch(&mut self, agreement: [u8; 32]) -> io::Result<()> {
        self.send_ordering(|route, now_ms| {
            let cert = route
                .ordering_certificate
                .as_ref()
                .ok_or(RelayError::Unregistered)?;
            route
                .session
                .configure_watch_at(cert, agreement, now_ms, &mut route.encoded)
        })
    }

    /// See `ClientSession::set_ordering_restore`.
    pub(super) fn set_ordering_restore(&mut self, restoring: bool) {
        if let Some(route) = self.lock().relay.as_mut() {
            route.session.set_ordering_restore(restoring);
        }
    }

    /// Runs `apply` on the current relay session, if any.
    fn with_session<T>(&mut self, apply: impl FnOnce(&mut ClientSession) -> T) -> Option<T> {
        active_relay(&mut self.lock().relay).map(|route| apply(&mut route.session))
    }

    /// See `ClientSession::seal_ordering_batch`.
    pub fn seal_ordering_batch(&mut self, plaintext: &[u8]) -> io::Result<u64> {
        self.with_session(|session| session.seal_ordering_batch(plaintext))
            .ok_or_else(|| io::Error::other("no relay route"))?
            .map_err(relay_io_error)
    }

    /// See `ClientSession::ordering_accepted_through`.
    pub(super) fn ordering_accepted_through(&self) -> Option<u64> {
        self.lock()
            .relay
            .as_ref()
            .filter(|route| route.retiring.is_none())?
            .session
            .ordering_accepted_through()
    }

    /// See `ClientSession::queue_ordering_checksums`.
    pub fn queue_ordering_checksums(&mut self, samples: &[(u32, u32)]) -> io::Result<()> {
        let mut io = self.lock();
        let route =
            active_relay(&mut io.relay).ok_or_else(|| io::Error::other("no relay route"))?;
        let now_ms = route.now_ms();
        route
            .session
            .queue_ordering_checksums(samples, now_ms)
            .map_err(relay_io_error)
    }

    /// See `ClientSession::queue_ordering_pace`.
    pub fn queue_ordering_pace(
        &mut self,
        pace: vera20k_relay_protocol::OrderPace,
        frames_per_second: u16,
        tick_micros: Option<u32>,
    ) {
        self.with_session(|session| {
            session.queue_ordering_pace(pace, frames_per_second, tick_micros)
        });
    }

    /// The sequencing layer's stream position for the uplink scheduler:
    /// its watermark, gap state and turn length (spec §6.3, §6.7).
    pub(super) fn report_ordering_position(
        &mut self,
        recv_next: u64,
        gap: Option<vera20k_relay_protocol::OrderingGap>,
        turn_ms: u32,
    ) {
        let mut io = self.lock();
        let Some(route) = active_relay(&mut io.relay) else {
            return;
        };
        let now_ms = route.now_ms();
        route.session.set_ordering_received_next(recv_next);
        route.session.set_ordering_gap(gap, now_ms);
        route.session.set_ordering_turn_ms(turn_ms);
    }

    /// Sends the UPLINK the scheduler wants this service, if any (spec §6.3).
    pub(super) fn poll_uplink(&mut self) -> io::Result<bool> {
        let mut io = self.lock();
        let io = &mut *io;
        let Some(route) = active_relay(&mut io.relay) else {
            return Ok(false);
        };
        let now_ms = route.now_ms();
        if !route.session.poll_uplink(now_ms, &mut route.encoded) {
            return Ok(false);
        }
        io.primary.send_to(&route.encoded, route.address)?;
        Ok(true)
    }

    /// Sends the fallback PULL the session wants, if any (spec §7.7).
    pub(super) fn poll_repair_pull(&mut self) -> io::Result<bool> {
        let mut io = self.lock();
        let io = &mut *io;
        let Some(route) = active_relay(&mut io.relay) else {
            return Ok(false);
        };
        let now_ms = route.now_ms();
        if !route.session.poll_repair_pull(now_ms, &mut route.encoded) {
            return Ok(false);
        }
        io.primary.send_to(&route.encoded, route.address)?;
        Ok(true)
    }

    /// See `ClientSession::link_stats`.
    pub fn relay_link_stats(&self) -> Option<vera20k_relay_protocol::ClientLinkStats> {
        self.lock()
            .relay
            .as_ref()
            .map(|route| route.session.link_stats())
    }

    /// Active hop generation on the relay route, incremented on hop renewal.
    pub fn relay_hop_session(&self) -> Option<u32> {
        self.lock()
            .relay
            .as_ref()
            .map(|route| route.hop_generation)
    }

    pub fn pull_ordering(&mut self, next_sequence: u64) -> io::Result<Option<(u32, u64)>> {
        let mut marker = None;
        self.send_ordering(|route, now_ms| {
            route
                .session
                .pull_ordering_at(next_sequence, now_ms, &mut route.encoded)?;
            marker = vera20k_relay_protocol::envelope::peek(
                vera20k_relay_protocol::envelope::Direction::Up,
                &route.encoded,
            )
            .ok()
            .filter(|header| header.session != 0)
            .map(|header| (route.hop_generation, u64::from(header.sequence)));
            Ok(())
        })?;
        Ok(marker)
    }

    pub fn control_ordering_pause(
        &mut self,
        request_id: u64,
        expected_epoch: u64,
        paused: bool,
    ) -> io::Result<()> {
        self.send_ordering(|route, now_ms| {
            route.session.control_ordering_pause_at(
                request_id,
                expected_epoch,
                paused,
                now_ms,
                &mut route.encoded,
            )
        })
    }

    /// VERA: asks the relay to run the match at `frames_per_second`; ID 0
    /// with rate 0 only advertises support (relay README "Speed").
    pub fn control_ordering_speed(
        &mut self,
        request_id: u64,
        frames_per_second: u16,
    ) -> io::Result<()> {
        self.send_ordering(|route, now_ms| {
            route.session.control_ordering_speed_at(
                request_id,
                frames_per_second,
                now_ms,
                &mut route.encoded,
            )
        })
    }

    pub fn leave_ordering(&mut self) -> io::Result<()> {
        self.send_ordering(|route, now_ms| {
            route.session.leave_ordering_at(now_ms, &mut route.encoded)
        })
    }

    fn send_ordering(
        &mut self,
        encode: impl FnOnce(&mut RelayRoute, u64) -> Result<(), RelayError>,
    ) -> io::Result<()> {
        let mut io = self.lock();
        let io = &mut *io;
        let route =
            active_relay(&mut io.relay).ok_or_else(|| io::Error::other("no relay route"))?;
        let now_ms = route.now_ms();
        encode(route, now_ms).map_err(relay_io_error)?;
        io.primary
            .send_to(&route.encoded, route.address)
            .map(|_| ())
    }

    pub fn pop_ordering_received(&mut self) -> Option<vera20k_relay_protocol::OrderEvent> {
        self.pop_ordering_received_with_time()
            .map(|received| received.event)
    }

    pub(super) fn pop_ordering_received_with_time(&mut self) -> Option<ReceivedOrderEvent> {
        self.lock().relay.as_mut()?.ordering_inbox.pop_front()
    }

    pub fn renew_relay(
        &mut self,
        address: SocketAddr,
        ticket: &[u8],
        key: [u8; 32],
        payload_key: [u8; 32],
    ) -> io::Result<()> {
        let result = self.lock().renew_relay(address, ticket, key, payload_key);
        self.wake();
        result
    }

    pub fn retire_relay(&mut self) {
        self.lock().retire_relay();
        self.wake();
    }

    /// The player leaves the match this game has loaded, or loads again after
    /// a crash. The relay hears it also from one it had no Ready from, as
    /// after a lost connection.
    pub fn leave_relay(&mut self) {
        self.lock().leave_relay(None);
        self.wake();
    }

    /// The player leaves this game but not their match, which they may come
    /// back to. Nothing tells the relay, so it holds their place as long as it
    /// does any silent player's.
    pub fn drop_relay(&mut self) {
        self.lock().retire_route(false, None);
        self.wake();
    }

    /// The match on this relay route will not begin here: its start failed, or
    /// the player closed the game. `farewell`, a global message, goes to every
    /// other player at once: the relay tells nobody who still loads that a
    /// player left. The Leave follows, also for a player who never reported
    /// ready, whose place [`Self::retire_relay`] gives up without a word.
    pub fn abandon_start(&mut self, farewell: &[u8]) {
        self.lock().abandon_start(farewell);
        self.wake();
    }

    pub fn relay_retirement_pending(&self) -> bool {
        self.lock()
            .relay
            .as_ref()
            .is_some_and(|route| route.retiring.is_some())
    }

    pub fn begin_relay_peer_probes(&mut self, sources: &[u8]) -> io::Result<()> {
        let result = self.lock().begin_relay_peer_probes(sources);
        self.wake();
        result
    }

    pub fn relay_peer_round_trips(&self) -> Option<Vec<(u8, u32)>> {
        self.lock().relay_peer_round_trips()
    }
    pub fn primary_addr(&self) -> io::Result<SocketAddr> {
        self.lock().primary_addr()
    }
    pub fn alternate_addr(&self) -> io::Result<SocketAddr> {
        self.lock().alternate_addr()
    }
    pub fn retry_timing(&self) -> super::reliable::RetryTiming {
        self.lock().retry_timing()
    }
    pub fn clear_pending_sends(&mut self) {
        self.lock().clear_pending_sends();
    }
    pub fn reset_session(&mut self) {
        self.lock().reset_session();
    }
    pub fn set_broadcast_targets(&mut self, targets: &[SocketAddr]) -> io::Result<()> {
        self.lock().set_broadcast_targets(targets)
    }
    pub fn response_time(&self) -> u32 {
        self.lock().response_time()
    }
    pub fn reset_response_time(&mut self, clear: bool) {
        self.lock().reset_response_time(clear);
    }
    pub fn set_retry_timing(
        &mut self,
        timing: super::reliable::RetryTiming,
        apply_to_global: bool,
    ) {
        self.lock().set_retry_timing(timing, apply_to_global);
    }

    /// Quiesce the worker and give terminal queued control one physical service
    /// pass before the caller drops these same sockets. A wake-only `service`
    /// can lose its final attempt when Drop stops the worker first.
    /// Sample the fresh wall bucket under the I/O lock, after the worker joins.
    /// This is a bounded attempt, not an ACK drain or a change to retry policy;
    /// ordinary Drop still discards unsent traffic without sampling a clock.
    pub fn service_before_close(&mut self, wall_bucket: fn() -> u32) -> UdpServiceReport {
        self.stop_io_pump();
        let mut io = self.lock();
        let report = io.service(wall_bucket(), IO_PUMP_RECEIVE_BUDGET);
        io.pending_report.accumulate(report);
        std::mem::take(&mut io.pending_report)
    }

    /// In worker mode, the caller's now may predate lengthy Logic/render work.
    /// Never apply it to I/O state. Wake the sole physical service owner and
    /// consume its aggregate once; manual-clock consumers retain exact service.
    /// Each call also tells the worker the game thread is still there.
    pub fn service(&mut self, now_ticks: u32) -> UdpServiceReport {
        let wall_bucket = self.pump.as_ref().map(|pump| pump.wall_bucket);
        let mut io = self.lock();
        // Sampled under the lock, as the worker samples its own.
        io.game_serviced = wall_bucket.map_or(now_ticks, |bucket| bucket());
        if wall_bucket.is_none() {
            return io.service(now_ticks, usize::MAX);
        }
        let report = std::mem::take(&mut io.pending_report);
        drop(io);
        self.wake();
        report
    }

    pub fn pop_received(&mut self) -> Option<ReceivedMessage> {
        let message = self.lock().pop_received();
        self.wake();
        message
    }

    pub fn pop_global_received(&mut self) -> Option<GlobalMessage> {
        let message = {
            let mut io = self.lock();
            if self.pump.is_some() {
                // The old App pop -> service -> pop loop retires a consumed
                // head before inspecting the next control. Physical service
                // is asynchronous now; keep that LOGICAL receive step here,
                // through the same owner, with no clock, I/O or new inbox.
                // Indexed loading consumption and every unconsumed entry keep
                // their original order. Manual service semantics stay native.
                io.global.retire_consumed();
            }
            io.pop_global_received()
        };
        self.wake();
        message
    }
}

impl Drop for LanUdpTransport {
    fn drop(&mut self) {
        self.stop_io_pump();
    }
}

static NEXT_RELAY_HOP_GENERATION: AtomicU32 = AtomicU32::new(1);

fn next_relay_hop_generation() -> u32 {
    NEXT_RELAY_HOP_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// Only the physical route changes. Reliable delivery, endpoint lookup and
/// all game bytes retain their existing owners above this authenticated layer.
struct RelayRoute {
    address: SocketAddr,
    session: ClientSession,
    /// Monotonic counter incremented on every relay route creation and hop renewal.
    hop_generation: u32,
    renewing: Option<ClientSession>,
    // The hop that `session` renewed. The relay sends under its key until the
    // first packet under the new one gets through.
    replaced: Option<ClientSession>,
    // `(last_attempt_ms, attempts)` for fast renewal handshake retries while
    // `renewing` is pending, independent of `session`'s keepalive cadence.
    renewing_probe: Option<(u64, u32)>,
    encoded: Vec<u8>,
    last_probe: Option<u32>,
    last_response: Option<u32>,
    // The newest answer, else the first service: where its silence began.
    // A browser route change clears `last_response` and keeps this.
    heard: Option<u32>,
    peer_probes: Option<Vec<PeerProbe>>,
    ordering_certificate: Option<Vec<u8>>,
    // Dropped excess packets are recovered from the immutable stream cursor.
    // This bounds worker memory even while the UI/simulation thread is paused.
    ordering_inbox: VecDeque<ReceivedOrderEvent>,
    // The relay session's monotonic millisecond clock (spec §6.5).
    clock: RelayClock,
    retiring: Option<RelayRetirement>,
}

/// The relay session's millisecond clock. Precise: send times at encoding
/// and receive times at the socket read, as spec §6.5 asks. Manual: the
/// caller's wall bucket of the current `service`, so manual-clock consumers
/// see the time they drive.
#[derive(Debug, Clone, Copy)]
enum RelayClock {
    Precise(Instant),
    Manual(u64),
}

// One relay datagram may pack a turn's or a whole repair page's entries.
/// Holds up to four full watcher `PULL` replies (each up to 1,021 events:
/// one `STATUS` plus 4×255 `PACK` entries) without dropping records while a
/// catch-up simulation slice runs.
const ORDERING_INBOX_EVENTS: usize = 4096;

impl RelayRoute {
    /// `at` on the session's millisecond clock.
    fn clock_ms(&self, at: Instant) -> u64 {
        match self.clock {
            RelayClock::Precise(epoch) => at.saturating_duration_since(epoch).as_millis() as u64,
            RelayClock::Manual(now_ms) => now_ms,
        }
    }

    fn now_ms(&self) -> u64 {
        self.clock_ms(Instant::now())
    }

    fn push_ordering(
        &mut self,
        event: vera20k_relay_protocol::OrderEvent,
        received_at: Instant,
        pack_end: bool,
    ) {
        if self.ordering_inbox.len() < ORDERING_INBOX_EVENTS {
            self.ordering_inbox.push_back(ReceivedOrderEvent {
                event,
                received_at,
                pack_end,
            });
        }
    }
}

/// The route that takes new ordering traffic: a retiring route only resends
/// its Leave until the relay acknowledges it.
fn active_relay(relay: &mut Option<RelayRoute>) -> Option<&mut RelayRoute> {
    relay.as_mut().filter(|route| route.retiring.is_none())
}

struct RelayRetirement {
    last_sent: Option<u32>,
    attempts: u16,
    // The other players' datagram of a start this player gave up.
    farewell: Option<Vec<u8>>,
}

impl RelayRetirement {
    /// How many rounds go out before the relay counts as gone.
    fn rounds(&self) -> u16 {
        if self.farewell.is_some() {
            RELAY_FAREWELL_COPIES + RELAY_FAREWELL_LEAVES
        } else {
            LEAVE_ATTEMPTS
        }
    }

    /// Ticks from the last round to the next.
    fn interval(&self) -> u32 {
        if self.farewell.is_some() && self.attempts <= RELAY_FAREWELL_COPIES {
            RELAY_FAREWELL_TICKS
        } else {
            RELAY_LEAVE_TICKS
        }
    }

    /// Whether the next round carries the Leave.
    fn leaves(&self) -> bool {
        self.farewell.is_none() || self.attempts >= RELAY_FAREWELL_COPIES
    }
}

struct PeerProbe {
    source: u8,
    endpoint: SocketAddr,
    sequence: u32,
    elapsed: Option<u32>,
    replacements: u8,
}

impl std::fmt::Debug for RelayRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayRoute")
            .field("address", &self.address)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

impl UdpIo {
    fn use_precise_relay_clock(&mut self) {
        self.precise_relay_clock = true;
        if let Some(route) = self.relay.as_mut()
            && let RelayClock::Manual(now_ms) = route.clock
        {
            let now = Instant::now();
            let epoch = now
                .checked_sub(Duration::from_millis(now_ms))
                .unwrap_or(now);
            route.clock = RelayClock::Precise(epoch);
        }
    }

    /// Explicit bind addresses allow independent clients/tests to select
    /// interfaces or ephemeral ports. A failure drops any socket already
    /// opened by this call; no partially open transport escapes.
    #[cfg(all(
        feature = "wasm",
        not(feature = "wasm-net"),
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    fn bind(_: UdpBindConfig, _: LanConnections) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "LAN play is unavailable in the single-player browser build",
        ))
    }

    #[cfg(any(
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
        all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn bind(config: UdpBindConfig, connections: LanConnections) -> io::Result<Self> {
        let primary = SocketSet::bind(config.primary, "primary")?;
        primary.set_nonblocking(true)?;
        let alternate = SocketSet::bind(config.alternate, "alternate")?;
        alternate.set_nonblocking(true)?;
        let global = GlobalChannel::new(GlobalConfig::default(), connections.retry_timing());
        Ok(Self {
            primary,
            alternate,
            primary_send: UdpSendQueue::default(),
            alternate_send: UdpSendQueue::default(),
            connections,
            global,
            broadcast_targets: Vec::new(),
            relay: None,
            relay_absent: false,
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            relay_gateway: None,
            lan_scope: None,
            retired_lan_receipts: None,
            pending_report: UdpServiceReport::default(),
            precise_relay_clock: false,
            game_serviced: 0,
        })
    }

    /// Bind the accepted GO/Type13 admission before loading. Bootstrap sends
    /// remain plain, while an already-active peer's exact-scoped global loading
    /// data/ACKs can be received. The application owns the scope and validates
    /// it inside loading progress too; no private traffic is admitted yet.
    fn prepare_lan_scope(&mut self, scope: SessionScope) -> io::Result<()> {
        if self.relay.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "relay and LAN match scope are mutually exclusive",
            ));
        }
        if scope.epoch == [0; 16] || scope.revision == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid LAN match scope",
            ));
        }
        if let Some(current) = self.lan_scope {
            if current.scope() == scope {
                return Ok(());
            }
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "LAN match scope must be retired before replacement",
            ));
        }
        self.lan_scope = Some(LanScopeState::Prepared(scope));
        Ok(())
    }

    /// Promote the admitted route at install_gameplay before installing fresh
    /// private channels. Exact-scoped global loading may cross this boundary;
    /// plain private packets and ACKs never do. Existing raw attempts retain
    /// their original encoding, and reliable owners retain retry/sequence state.
    /// The scope is public session identity, not authentication or a secret.
    fn set_lan_scope(&mut self, scope: SessionScope) -> io::Result<()> {
        self.prepare_lan_scope(scope)?;
        self.lan_scope = Some(LanScopeState::Active(scope));
        self.retired_lan_receipts = None;
        Ok(())
    }

    fn lan_scope(&self) -> Option<SessionScope> {
        self.lan_scope.map(LanScopeState::scope)
    }

    /// Returning to discovery must not reframe a previous match's queued
    /// messages under an unscoped lobby or a later match. Reuse the same
    /// manager reset540A80/540B40; no second reliability history is introduced.
    fn clear_lan_scope(&mut self) {
        if self.lan_scope.is_some() {
            self.reset_session();
        }
    }

    /// Configure a ticket granted over authenticated HTTPS. The ticket and
    /// its per-client key are deliberately absent from Debug and diagnostics.
    /// `relay_ready` changes only after a real UDP challenge/response round trip.
    fn enable_relay(
        &mut self,
        address: SocketAddr,
        ticket: &[u8],
        packet_key: [u8; 32],
        payload_key: [u8; 32],
    ) -> io::Result<()> {
        if self
            .relay
            .as_ref()
            .is_some_and(|route| route.retiring.is_some())
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Waiting to confirm departure from the previous online match.",
            ));
        }
        if self.lan_scope.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "relay and LAN match scope are mutually exclusive",
            ));
        }
        if address.port() == 0
            || address.ip().is_unspecified()
            || is_broadcast_address(address)
            || address.ip().is_multicast()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid relay address",
            ));
        }
        let session =
            ClientSession::new(ticket, packet_key, payload_key).map_err(relay_io_error)?;
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        let session = {
            let mut session = session;
            // Browser relay datagrams ride the gateway's WebSocket.
            session.use_stream_transport();
            let gateway = self.relay_gateway.as_deref().unwrap_or(browser_proxy_url());
            self.primary.set_relay(address, gateway)?;
            self.alternate.set_relay(address, gateway)?;
            session
        };
        self.relay = Some(RelayRoute {
            address,
            session,
            hop_generation: next_relay_hop_generation(),
            renewing: None,
            replaced: None,
            renewing_probe: None,
            encoded: Vec::with_capacity(vera20k_relay_protocol::MAX_DATAGRAM),
            last_probe: None,
            last_response: None,
            heard: None,
            peer_probes: None,
            ordering_certificate: None,
            ordering_inbox: VecDeque::new(),
            clock: if self.precise_relay_clock {
                RelayClock::Precise(Instant::now())
            } else {
                RelayClock::Manual(0)
            },
            retiring: None,
        });
        self.relay_absent = false;
        self.global.require_authenticated_acknowledgments();
        self.broadcast_targets = vec![SocketAddr::from((Ipv4Addr::BROADCAST, DEFAULT_LAN_PORT))];
        Ok(())
    }

    fn relay_ready(&self) -> bool {
        self.relay
            .as_ref()
            .is_some_and(|route| route.retiring.is_none() && route.session.is_ready())
    }

    fn relay_source(&self) -> Option<u8> {
        self.relay.as_ref().map(|route| route.session.source())
    }

    fn relay_expires(&self) -> Option<u64> {
        self.relay.as_ref().map(|route| route.session.expires())
    }

    /// Rotate only the outer credential. Existing private/global queues,
    /// packet sequence numbers, sockets and virtual endpoints remain intact.
    fn renew_relay(
        &mut self,
        address: SocketAddr,
        ticket: &[u8],
        key: [u8; 32],
        payload_key: [u8; 32],
    ) -> io::Result<()> {
        if self.relay.is_none() && self.relay_absent {
            // The lobby's reply to a renewal asked before the route was
            // released: the place it would renew is gone.
            return Ok(());
        }
        let route = self
            .relay
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no relay route"))?;
        if route.retiring.is_some() {
            // The cached terminal capability remains valid after hop expiry.
            // A late HTTPS renewal must not replace its ACK/nonce identity.
            return Ok(());
        }
        if address != route.address {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relay renewal changed the route",
            ));
        }
        if route.session.same_lease(ticket)
            || route
                .renewing
                .as_ref()
                .is_some_and(|session| session.same_lease(ticket))
        {
            return Ok(());
        }
        let current = route.renewing.as_ref().unwrap_or(&route.session);
        route.renewing = Some(
            current
                .renewal(ticket, key, payload_key)
                .map_err(relay_io_error)?,
        );
        route.renewing_probe = None;
        Ok(())
    }

    /// Retire game traffic immediately, retaining only the same route's
    /// explicit terminal request until its authenticated acknowledgement.
    fn retire_relay(&mut self) {
        let leaves = self.relay.as_ref().is_some_and(|route| {
            route.retiring.is_some() || route.session.ordering_is_configured()
        });
        self.retire_route(leaves, None);
    }

    /// See [`LanUdpTransport::abandon_start`].
    fn abandon_start(&mut self, farewell: &[u8]) {
        let farewell = self
            .global
            .terminal_frame(farewell)
            .map(|frame| [&udp_checksum(&frame).to_le_bytes()[..], &frame].concat());
        self.leave_relay(farewell);
    }

    /// End this route's traffic with a Leave if the relay ever let it in.
    fn leave_relay(&mut self, farewell: Option<Vec<u8>>) {
        let admitted = self
            .relay
            .as_ref()
            .is_some_and(|route| route.session.is_admitted());
        self.retire_route(admitted, farewell);
    }

    /// End this route's traffic. A place that `leaves` keeps the route until
    /// the relay has acknowledged it, in the way it first began to leave.
    fn retire_route(&mut self, leaves: bool, farewell: Option<Vec<u8>>) {
        self.reset_session();
        self.broadcast_targets.clear();
        if let Some(route) = self.relay.as_mut()
            && leaves
        {
            route.renewing = None;
            route.replaced = None;
            route.renewing_probe = None;
            route.peer_probes = None;
            route.ordering_inbox.clear();
            route.retiring.get_or_insert(RelayRetirement {
                last_sent: None,
                attempts: 0,
                farewell,
            });
        } else {
            self.relay = None;
        }
    }

    /// Measure the complete peer path using the existing global reliable
    /// send/ACK queue. Call after every member has completed relay admission.
    /// This probe has no second retry timer and no application command payload.
    fn begin_relay_peer_probes(&mut self, sources: &[u8]) -> io::Result<()> {
        let route = self
            .relay
            .as_mut()
            .filter(|route| route.session.is_ready())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "relay is not admitted"))?;
        if route.peer_probes.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "peer probes already started",
            ));
        }
        if sources.len() >= usize::from(RELAY_MAX_PEERS)
            || sources.iter().enumerate().any(|(index, source)| {
                *source == route.session.source()
                    || *source >= RELAY_MAX_PEERS
                    || sources[..index].contains(source)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid peer probe roster",
            ));
        }
        let endpoints = sources
            .iter()
            .map(|&source| relay_peer_endpoint(source).map_err(relay_io_error))
            .collect::<io::Result<Vec<_>>>()?;
        let batch = self
            .global
            .send_reliable_batch(&[], &endpoints)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::WouldBlock, "global send queue is full")
            })?;
        route.peer_probes = Some(
            sources
                .iter()
                .zip(endpoints)
                .zip(batch.sequences())
                .map(|((&source, endpoint), sequence)| PeerProbe {
                    source,
                    endpoint,
                    sequence,
                    elapsed: None,
                    replacements: 0,
                })
                .collect(),
        );
        Ok(())
    }

    /// A reliable attempt expires after about 10 s. The lobby waits 30 s.
    /// Reuse the freed slot for a new measurement, with its own sequence
    /// and first-send time. A late ACK of the old attempt cannot time it.
    fn discard_failed_global_sends(&mut self) -> usize {
        let Some(probes) =
            active_relay(&mut self.relay).and_then(|route| route.peer_probes.as_mut())
        else {
            return self.global.discard_failed_sends();
        };
        let mut retry = Vec::new();
        let mut failed = self.global.discard_failed_with(|destination, sequence| {
            if let Some(index) = probes.iter().position(|p| {
                p.elapsed.is_none()
                    && p.replacements < 2
                    && p.sequence == sequence
                    && destination == GlobalDestination::direct(p.endpoint)
            }) {
                retry.push(index);
            }
        });
        for index in retry {
            if let Some(probe) = probes.get_mut(index)
                && let Some(sequence) = self
                    .global
                    .send_reliable_batch(&[], &[probe.endpoint])
                    .and_then(|batch| batch.sequences().next())
            {
                probe.sequence = sequence;
                probe.replacements += 1;
                failed -= 1;
            }
        }
        failed
    }

    /// One actual round-trip measurement per remote canonical source, in ms.
    /// A zero is a measured sub-bucket RTT, never an absent observation.
    fn relay_peer_round_trips(&self) -> Option<Vec<(u8, u32)>> {
        self.relay
            .as_ref()?
            .peer_probes
            .as_ref()?
            .iter()
            .map(|probe| Some((probe.source, probe.elapsed?.saturating_mul(16))))
            .collect()
    }

    fn primary_addr(&self) -> io::Result<SocketAddr> {
        self.primary.local_addr()
    }

    fn alternate_addr(&self) -> io::Result<SocketAddr> {
        self.alternate.local_addr()
    }

    /// Timing is manager state; constructing private peers after GO inherits
    /// the active settings instead of reinstating lobby defaults.
    fn retry_timing(&self) -> super::reliable::RetryTiming {
        self.connections.retry_timing()
    }

    /// Never deliver a queued LAN packet through a new network mod or
    /// send a delayed mod retry out of a physical socket after leaving.
    /// Called under the same lock that changes both sockets' routes.
    fn retire_virtual_route(&mut self) {
        self.global.retire_virtual_route();
        for queue in [&mut self.primary_send, &mut self.alternate_send] {
            queue.pending.retain(|packet| !is_virtual_net_addr(packet.endpoint));
        }
        let retired: Vec<_> = self.connections.peers()
            .filter_map(|(id, endpoint)| is_virtual_net_addr(endpoint).then_some(id))
            .collect();
        for id in retired {
            self.connections.remove_peer(id);
        }
    }

    /// Interface7B1D10 clears both raw send FIFOs. This does not reset the
    ///independent reliable/global owners or discard their pending messages.
    fn clear_pending_sends(&mut self) {
        self.primary_send.pending.clear();
        self.alternate_send.pending.clear();
    }

    /// Manager initialization540A80/540B40 begins a fresh outer lobby visit:
    /// discard private/global traffic and raw attempts, retaining this portable
    /// socket pair and its configured discovery targets.
    fn reset_session(&mut self) {
        self.clear_pending_sends();
        self.connections.reset();
        self.global.reset();
        self.lan_scope = None;
        self.retired_lan_receipts = None;
        self.pending_report = UdpServiceReport::default();
    }

    /// UDPInterface's target list7B2FF0/7B2F90. The caller explicitly chooses
    /// IPv4 LAN discovery targets; retail LAN's IPX broadcast is excluded.
    /// Preserve insertion order while avoiding duplicate wire broadcasts.
    fn set_broadcast_targets(&mut self, targets: &[SocketAddr]) -> io::Result<()> {
        self.primary.set_broadcast(!targets.is_empty())?;
        self.broadcast_targets.clear();
        for target in targets {
            if self.primary.socket_for(*target).is_ok() && !self.broadcast_targets.contains(target) {
                self.broadcast_targets.push(*target);
            }
        }
        Ok(())
    }

    /// Manager542450 takes an unsigned maximum over private RTTs and its
    /// optional +50 channel; it never reads the primary +48 global channel.
    /// The optional channel is not represented by this direct-LAN transport.
    fn response_time(&self) -> u32 {
        self.connections
            .peers()
            .filter_map(|(id, _)| self.connections.mean_response_time(id))
            .fold(0, u32::max)
    }

    /// IPXManager::ResetResponseTime542EC0 forwards the caller's flag to
    /// private peers and always clears the primary-global history. Socket,
    /// raw datagram and reliable delivery ownership are unaffected.
    fn reset_response_time(&mut self, clear: bool) {
        self.connections.reset_response_time(clear);
        self.global.reset_response_time(true);
    }

    fn set_retry_timing(&mut self, timing: super::reliable::RetryTiming, apply_to_global: bool) {
        self.connections.set_timing(timing);
        if apply_to_global {
            self.global.set_timing(timing);
        }
    }

    /// One pass of the I/O worker (`start_io_pump`) at its own `now_ticks`.
    /// After a crash it does nothing; while the game thread has not serviced
    /// a live relay route for `GAME_STALL_TICKS` it leaves that route alone,
    /// keepalive and UPLINK heartbeat included, until the game services again.
    /// A route being retired keeps its Leave retries, and a LAN transport
    /// keeps its worker: a hidden lobby or room is serviced only from here.
    fn background_pass(&mut self, now_ticks: u32, crashed: bool) {
        // Signed, as `absent`: a game sample a bucket newer is no stall. A
        // hang across the 2^28-bucket wrap (49.7 days of uptime) goes unseen
        // until the game services again.
        let stalled = self
            .relay
            .as_ref()
            .is_some_and(|route| route.retiring.is_none())
            && now_ticks.wrapping_sub(self.game_serviced) as i32 > GAME_STALL_TICKS;
        if crashed || stalled {
            return;
        }
        let report = self.service(now_ticks, IO_PUMP_RECEIVE_BUDGET);
        self.pending_report.accumulate(report);
    }

    ///541820 drains received datagrams before servicing private connections.
    /// Ordinary private/global ACKs use primary UDP7B3C5B even when received on
    /// the alternate socket.48C2CB/53FEC3 select alternate only for manager+4C,
    /// the separate CDEF router connection; that connection is not owned here.
    /// Ordinary queued sends also use primary UDP7B3C5B. The connection
    /// owner alone decides retries, sequence order and peer failure identity.
    fn service(&mut self, now_ticks: u32, receive_budget: usize) -> UdpServiceReport {
        let mut report = UdpServiceReport::default();
        if let Some(route) = self.relay.as_mut()
            && let RelayClock::Manual(now_ms) = &mut route.clock
        {
            *now_ms = (*now_ms).max(u64::from(now_ticks) * 16);
        }
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        if self.primary.take_route_change() {
            // A replacement WS owns a new UDP source port. Reuse the existing
            // challenge and retry owners; physical loss never means Leave.
            if let Some(route) = self.relay.as_mut() {
                route.session.forget_readiness();
                if let Some(renewing) = route.renewing.as_mut() {
                    renewing.forget_readiness();
                }
                route.last_probe = None;
                route.renewing_probe = None;
                route.last_response = None;
            }
        }
        let mut leave_unacknowledged = false;
        let mut absent = false;
        if let Some(route) = self.relay.as_mut() {
            if let Some(retiring) = route.retiring.as_mut() {
                let due = retiring
                    .last_sent
                    .is_none_or(|last| now_ticks.wrapping_sub(last) >= retiring.interval());
                leave_unacknowledged = due && retiring.attempts == retiring.rounds();
                if due && !leave_unacknowledged {
                    let leaves = retiring.leaves();
                    retiring.last_sent = Some(now_ticks);
                    retiring.attempts += 1;
                    let now_ms = route.now_ms();
                    let farewell = route
                        .retiring
                        .as_ref()
                        .and_then(|retiring| retiring.farewell.as_deref());
                    let mut send = |encoded: Result<(), RelayError>, bytes: &[u8]| {
                        if let Err(error) = encoded
                            .map_err(relay_io_error)
                            .and_then(|()| self.primary.send_to(bytes, route.address).map(|_| ()))
                        {
                            record_io_error(
                                &mut report,
                                UdpChannel::Primary,
                                UdpIoOperation::Send,
                                error,
                            );
                        }
                    };
                    if let Some(farewell) = farewell {
                        let everyone = vera20k_relay_protocol::BROADCAST;
                        let encoded =
                            route
                                .session
                                .data_at(everyone, farewell, now_ms, &mut route.encoded);
                        send(encoded, &route.encoded);
                    }
                    if leaves {
                        let encoded = route.session.leave_ordering_at(now_ms, &mut route.encoded);
                        send(encoded, &route.encoded);
                    }
                }
            } else {
                if route
                    .last_response
                    .is_some_and(|last| now_ticks.wrapping_sub(last) > RELAY_READINESS_TICKS)
                {
                    route.session.forget_readiness();
                }
                // Signed, as probe_due: a sample one bucket older than the
                // answer it follows is not 49 days of silence.
                route.heard = route.last_response.or(route.heard).or(Some(now_ticks));
                absent = route
                    .heard
                    .is_some_and(|heard| now_ticks.wrapping_sub(heard) as i32 > RELAY_ABSENT_TICKS);
                // Keep the NAT mapping alive even without player input. During
                // initial admission retry once a second; established routes ping
                // every two seconds, except at an interval that finds the hop
                // trading traffic both ways (`ClientSession::busy_both_ways`):
                // a match's UPLINKs and the relay's pushes are its keepalive.
                // These wall buckets never enter simulation.
                let established = route.session.is_ready();
                let interval = if established {
                    RELAY_PING_TICKS
                } else {
                    RELAY_HANDSHAKE_TICKS
                };
                if route
                    .last_probe
                    .is_none_or(|last| now_ticks.wrapping_sub(last) >= interval)
                {
                    route.last_probe = Some(now_ticks);
                    let now_ms = route.now_ms();
                    if !(established && route.session.busy_both_ways(now_ms)) {
                        match route.session.probe_at(now_ms, &mut route.encoded) {
                            Ok(()) => {
                                if let Err(error) =
                                    self.primary.send_to(&route.encoded, route.address)
                                {
                                    record_io_error(
                                        &mut report,
                                        UdpChannel::Primary,
                                        UdpIoOperation::Send,
                                        error,
                                    );
                                }
                            }
                            Err(error) => record_io_error(
                                &mut report,
                                UdpChannel::Primary,
                                UdpIoOperation::Send,
                                relay_io_error(error),
                            ),
                        }
                    }
                }
                let now_ms = route.now_ms();
                let retry_interval = route
                    .renewing_probe
                    .map(|(_, attempts)| route.session.renewal_retry_interval_ms(attempts));
                if let Some(candidate) = route.renewing.as_mut() {
                    let due = match (route.renewing_probe, retry_interval) {
                        (None, _) => true,
                        (Some((last, _)), Some(interval)) => {
                            now_ms.saturating_sub(last) >= interval
                        }
                        _ => false,
                    };
                    if due {
                        let next_attempts = route
                            .renewing_probe
                            .map_or(0, |(_, attempts)| attempts.saturating_add(1));
                        route.renewing_probe = Some((now_ms, next_attempts));
                        match candidate.retry_handshake_at(now_ms, &mut route.encoded) {
                            Ok(()) => {
                                if let Err(error) =
                                    self.primary.send_to(&route.encoded, route.address)
                                {
                                    record_io_error(
                                        &mut report,
                                        UdpChannel::Primary,
                                        UdpIoOperation::Send,
                                        error,
                                    );
                                }
                            }
                            Err(error) => record_io_error(
                                &mut report,
                                UdpChannel::Primary,
                                UdpIoOperation::Send,
                                relay_io_error(error),
                            ),
                        }
                    }
                }
                // The IO thread's UPLINK heartbeat while the game thread is
                // held up (spec §6.6); the session knows when one is due.
                // A game gone for good sends none (`background_pass`).
                let now_ms = route.now_ms();
                if route.renewing.is_none()
                    && route.session.heartbeat_uplink(now_ms, &mut route.encoded)
                    && let Err(error) = self.primary.send_to(&route.encoded, route.address)
                {
                    record_io_error(
                        &mut report,
                        UdpChannel::Primary,
                        UdpIoOperation::Send,
                        error,
                    );
                }
            }
        }
        if leave_unacknowledged {
            log::warn!("The relay did not acknowledge leaving the online match.");
            self.relay = None;
        }
        if absent {
            // Whatever still holds this transport (a match, its failure box,
            // the score screen) keeps it; only the dead route goes, so the IO
            // thread stops probing it. No Leave: the relay retired the place.
            log::warn!(
                "The game server was silent for ten minutes: this match's connection is released."
            );
            self.relay = None;
            self.relay_absent = true;
        }
        //Portable polling replaces Windows FD_WRITE notification timing.
        //Give each retained FIFO one write opportunity per pass; each later
        //enqueue still produces its native single-head synchronous attempt.
        service_send_queue(
            &self.primary,
            &mut self.relay,
            UdpChannel::Primary,
            &mut self.primary_send,
            &mut report,
        );
        service_send_queue(
            &self.alternate,
            &mut self.relay,
            UdpChannel::Alternate,
            &mut self.alternate_send,
            &mut report,
        );
        for (channel, sockets) in [
            (UdpChannel::Primary, &self.primary),
            (UdpChannel::Alternate, &self.alternate),
        ] {
            sockets.drain_ready(receive_budget, |socket, allowance| {
                let before = report.received_datagrams;
                drain_socket(
                    socket,
                    &self.primary,
                    &mut self.relay,
                    &mut self.primary_send,
                    self.lan_scope,
                    self.retired_lan_receipts.as_ref(),
                    channel,
                    &mut self.connections,
                    &mut self.global,
                    &self.broadcast_targets,
                    now_ticks,
                    allowance,
                    &mut report,
                );
                report.received_datagrams - before
            });
        }
        if self.relay.is_none()
            && let Some(bridge) = self.primary.virtual_bridge.clone()
        {
            drain_virtual_bridge(
                bridge.as_ref(),
                &self.primary,
                &mut self.relay,
                &mut self.primary_send,
                self.lan_scope,
                self.retired_lan_receipts.as_ref(),
                &mut self.connections,
                &mut self.global,
                &self.broadcast_targets,
                receive_budget,
                &mut report,
            );
        }
        // Manager542197 services the global channel first, discarding failed
        // global sends through5402D0 while continuing every private channel.
        if !self.global.service(now_ticks, &mut |destination, frame| {
            send_global_frame(
                &self.primary,
                &mut self.relay,
                self.lan_scope.and_then(LanScopeState::outgoing),
                UdpChannel::Primary,
                &mut self.primary_send,
                destination,
                &self.broadcast_targets,
                frame,
                &mut report,
            );
        }) {
            report.discarded_global_sends = self.discard_failed_global_sends();
        }
        while let Some(response) = self.global.pop_response_time() {
            if let Some(probes) = self
                .relay
                .as_mut()
                .and_then(|route| route.peer_probes.as_mut())
            {
                if let Some(probe) = probes.iter_mut().find(|probe| {
                    response.destination == GlobalDestination::direct(probe.endpoint)
                        && response.sequence == probe.sequence
                }) {
                    probe.elapsed = Some(response.elapsed);
                }
            }
        }
        report.failed_peer = self.connections.service(now_ticks, &mut |endpoint, frame| {
            send_frame(
                &self.primary,
                &mut self.relay,
                self.lan_scope.and_then(LanScopeState::outgoing),
                UdpChannel::Primary,
                &mut self.primary_send,
                endpoint,
                frame,
                &mut report,
            );
        });
        report
    }

    fn pop_received(&mut self) -> Option<ReceivedMessage> {
        self.connections.pop_received()
    }

    fn pop_global_received(&mut self) -> Option<GlobalMessage> {
        self.global.pop_received()
    }
}

/// IPv4 limited broadcast is the only address this transport broadcasts to.
pub(super) fn is_broadcast_address(address: SocketAddr) -> bool {
    matches!(address.ip(), IpAddr::V4(ip) if ip.is_broadcast())
}

/// Same host identity ignoring the port, while keeping an IPv6 scope id so
/// two interfaces using the same link-local address stay distinct.
pub fn same_host_address(a: SocketAddr, b: SocketAddr) -> bool {
    match (a, b) {
        (SocketAddr::V4(a), SocketAddr::V4(b)) => a.ip() == b.ip(),
        (SocketAddr::V6(a), SocketAddr::V6(b)) => {
            a.ip() == b.ip() && a.scope_id() == b.scope_id()
        }
        _ => false,
    }
}

/// One socket read and its receive time (spec §6.5): the read itself here,
/// where the native IO pump reads as datagrams arrive.
#[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
fn recv_from_at(socket: &UdpSocket, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr, Instant)> {
    let (length, source) = socket.recv_from(buffer)?;
    Ok((length, source, Instant::now()))
}

/// The browser drains between frames; its socket reports the arrival.
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
fn recv_from_at(socket: &UdpSocket, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr, Instant)> {
    socket.recv_from_at(buffer)
}

fn drain_socket(
    socket: &UdpSocket,
    ack_socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    ack_queue: &mut UdpSendQueue,
    lan_scope: Option<LanScopeState>,
    retired_lan_receipts: Option<&RetiredLanReceipts>,
    channel: UdpChannel,
    connections: &mut LanConnections,
    global: &mut GlobalChannel,
    broadcast_targets: &[SocketAddr],
    now_ticks: u32,
    receive_budget: usize,
    report: &mut UdpServiceReport,
) {
    // One extra byte distinguishes a full valid native buffer from an
    // oversized/truncated datagram on platforms whose recvfrom truncates.
    let mut bytes = [0; vera20k_relay_protocol::MAX_DATAGRAM + 1];
    for _ in 0..receive_budget {
        let (length, source, received_at) = match recv_from_at(socket, &mut bytes) {
            Ok(packet) => packet,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(10040) => {
                // Winsock recvfrom consumes/truncates an oversized datagram
                // with WSAEMSGSIZE, unlike POSIX's successful truncated read.
                // Both use the same safe malformed-packet rejection here.
                // learn.microsoft.com/windows/win32/api/winsock/nf-winsock-recvfrom
                report.received_datagrams += 1;
                report.malformed_datagrams += 1;
                continue;
            }
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(10054) => {
                // WSAECONNRESET: Winsock reports the ICMP port-unreachable an
                // earlier sendto drew on this later recvfrom. No datagram was
                // read and the socket stays usable; the ones behind it follow.
                // learn.microsoft.com/windows/win32/api/winsock/nf-winsock-recvfrom
                record_io_error(report, channel, UdpIoOperation::Receive, error);
                continue;
            }
            Err(error) => {
                record_io_error(report, channel, UdpIoOperation::Receive, error);
                break;
            }
        };
        report.received_datagrams += 1;
        if let Some(route) = relay.as_mut() {
            if source != route.address || length > vera20k_relay_protocol::MAX_DATAGRAM {
                report.malformed_datagrams += 1;
                continue;
            }
            let received_ms = route.clock_ms(received_at);
            if route.retiring.is_some() {
                match route.session.receive_at(&bytes[..length], received_ms) {
                    Ok(ServerEvent::Ordering(vera20k_relay_protocol::OrderEvent::Left)) => {
                        *relay = None;
                    }
                    Ok(_) => {} // No late game traffic enters a returned match.
                    Err(_) => report.malformed_datagrams += 1,
                }
                continue;
            }
            if let Some(event) = route
                .renewing
                .as_mut()
                .and_then(|session| session.receive_at(&bytes[..length], received_ms).ok())
            {
                match event {
                    ServerEvent::Ready => {
                        route.renewing_probe = None;
                        let mut next = route.renewing.take().expect("admitted candidate");
                        if next.adopt_ordering_from(&mut route.session).is_err() {
                            report.malformed_datagrams += 1;
                            continue;
                        }
                        route.replaced = Some(std::mem::replace(&mut route.session, next));
                        route.hop_generation = next_relay_hop_generation();
                        route.last_response = Some(now_ticks);
                        // The renewed hop subscribes at once (spec §4.7); for
                        // non-ordering routes (raw DATA staging) or pre-start
                        // hops where `poll_uplink` emits nothing, send a PING
                        // immediately so the relay promotes PendingPeer without
                        // waiting up to 2 s for the next keepalive.
                        let sent_cutover = route.session.poll_uplink(received_ms, &mut route.encoded)
                            || (!route.session.is_watching()
                                && route.session.probe_at(received_ms, &mut route.encoded).is_ok());
                        if sent_cutover
                            && let Err(error) = ack_socket.send_to(&route.encoded, route.address)
                        {
                            record_io_error(report, channel, UdpIoOperation::Send, error);
                        }
                        continue;
                    }
                    ServerEvent::Challenge(cookie) => {
                        match route
                            .renewing
                            .as_mut()
                            .expect("candidate")
                            .confirm_at(cookie, received_ms, &mut route.encoded)
                            .map_err(relay_io_error)
                            .and_then(|()| {
                                ack_socket
                                    .send_to(&route.encoded, route.address)
                                    .map(|_| ())
                            }) {
                            Ok(()) => route.renewing_probe = Some((received_ms, 0)),
                            Err(error) => {
                                record_io_error(report, channel, UdpIoOperation::Send, error);
                            }
                        }
                        continue;
                    }
                    // The session yields a candidate only CHALLENGE and the
                    // READY that promotes it; anything else is dropped.
                    ServerEvent::Payload { .. }
                    | ServerEvent::Ordering(_)
                    | ServerEvent::OrderingPack(_) => {
                        report.malformed_datagrams += 1;
                        continue;
                    }
                }
            }
            let datagram = &bytes[..length];
            let received = route
                .session
                .receive_at(datagram, received_ms)
                .or_else(|error| {
                    // Only what other players sent: the relay repeats its own
                    // ordering traffic under the new key.
                    route
                        .replaced
                        .as_mut()
                        .and_then(|hop| hop.receive_at(datagram, received_ms).ok())
                        .filter(|event| matches!(event, ServerEvent::Payload { .. }))
                        .ok_or(error)
                });
            match received {
                Ok(ServerEvent::Ordering(event)) => {
                    route.last_response = Some(now_ticks);
                    route.push_ordering(event, received_at, false);
                    continue;
                }
                Ok(ServerEvent::OrderingPack(events)) => {
                    route.last_response = Some(now_ticks);
                    let len = events.len();
                    for (index, event) in events.into_iter().enumerate() {
                        route.push_ordering(event, received_at, index + 1 == len);
                    }
                    continue;
                }
                Ok(ServerEvent::Payload { source, bytes }) => {
                    route.last_response = Some(now_ticks);
                    let Ok(source) = relay_peer_endpoint(source).map(SocketAddr::from) else {
                        report.malformed_datagrams += 1;
                        continue;
                    };
                    handle_scoped_datagram(
                        bytes,
                        source,
                        None,
                        ack_socket,
                        relay,
                        ack_queue,
                        lan_scope,
                        retired_lan_receipts,
                        connections,
                        global,
                        broadcast_targets,
                        report,
                    );
                    continue;
                }
                Ok(ServerEvent::Ready) => {
                    route.last_response = Some(now_ticks);
                    continue;
                }
                Ok(ServerEvent::Challenge(cookie)) => {
                    match route
                        .session
                        .confirm_at(cookie, received_ms, &mut route.encoded)
                    {
                        Ok(()) => {
                            if let Err(error) = ack_socket.send_to(&route.encoded, route.address) {
                                record_io_error(report, channel, UdpIoOperation::Send, error);
                            }
                        }
                        Err(error) => record_io_error(
                            report,
                            channel,
                            UdpIoOperation::Send,
                            relay_io_error(error),
                        ),
                    }
                    continue;
                }
                Err(_) => {
                    report.malformed_datagrams += 1;
                    continue;
                }
            }
        } else {
            // Replies to this subnet go to the module while it is active.
            // Accept those peers only from the same route.
            if ack_socket.virtual_route(source).is_some() {
                report.malformed_datagrams += 1;
                continue;
            }
            let datagram = &bytes[..length];
            handle_lan_datagram(
                datagram,
                source,
                ack_socket,
                relay,
                ack_queue,
                lan_scope,
                retired_lan_receipts,
                connections,
                global,
                broadcast_targets,
                report,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn drain_virtual_bridge(
    bridge: &dyn VirtualTransportIo,
    ack_socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    ack_queue: &mut UdpSendQueue,
    lan_scope: Option<LanScopeState>,
    retired_lan_receipts: Option<&RetiredLanReceipts>,
    connections: &mut LanConnections,
    global: &mut GlobalChannel,
    broadcast_targets: &[SocketAddr],
    receive_budget: usize,
    report: &mut UdpServiceReport,
) {
    for _ in 0..receive_budget {
        let Some(packet) = bridge.try_recv() else {
            break;
        };
        report.received_datagrams += 1;
        let source = SocketAddr::from((packet.peer, packet.src_port));
        if !is_virtual_net_addr(source) {
            report.malformed_datagrams += 1;
            continue;
        }
        handle_lan_datagram(
            &packet.payload,
            source,
            ack_socket,
            relay,
            ack_queue,
            lan_scope,
            retired_lan_receipts,
            connections,
            global,
            broadcast_targets,
            report,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_lan_datagram(
    datagram: &[u8],
    source: SocketAddr,
    ack_socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    ack_queue: &mut UdpSendQueue,
    lan_scope: Option<LanScopeState>,
    retired_lan_receipts: Option<&RetiredLanReceipts>,
    connections: &mut LanConnections,
    global: &mut GlobalChannel,
    broadcast_targets: &[SocketAddr],
    report: &mut UdpServiceReport,
) {
    let (datagram, source, received_scope) = if datagram.starts_with(LAN_SCOPE_MAGIC) {
        if lan_scope.is_none() {
            // Retired match bytes never enter plain lobby receive state.
            report.malformed_datagrams += 1;
            return;
        }
        if datagram.len() < LAN_SCOPE_HEADER_LEN + CHECKSUM_LEN
            || datagram.len() > UDP_DATAGRAM_CAPACITY
        {
            report.malformed_datagrams += 1;
            return;
        }
        let Some(scope) =
            SessionScope::decode(&datagram[LAN_SCOPE_MAGIC.len()..LAN_SCOPE_HEADER_LEN])
        else {
            report.malformed_datagrams += 1;
            return;
        };
        (&datagram[LAN_SCOPE_HEADER_LEN..], source, Some(scope))
    } else {
        (datagram, source, None)
    };
    handle_scoped_datagram(
        datagram,
        source,
        received_scope,
        ack_socket,
        relay,
        ack_queue,
        lan_scope,
        retired_lan_receipts,
        connections,
        global,
        broadcast_targets,
        report,
    );
}

#[allow(clippy::too_many_arguments)]
fn handle_scoped_datagram(
    datagram: &[u8],
    source: SocketAddr,
    received_scope: Option<SessionScope>,
    ack_socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    ack_queue: &mut UdpSendQueue,
    lan_scope: Option<LanScopeState>,
    retired_lan_receipts: Option<&RetiredLanReceipts>,
    connections: &mut LanConnections,
    global: &mut GlobalChannel,
    broadcast_targets: &[SocketAddr],
    report: &mut UdpServiceReport,
) {
    let Some((checksum, frame)) = datagram
        .split_first_chunk::<CHECKSUM_LEN>()
        .filter(|_| datagram.len() <= UDP_DATAGRAM_CAPACITY)
    else {
        report.malformed_datagrams += 1;
        return;
    };
    let checksum = u32::from_le_bytes(*checksum);
    //7B3F82..7B3FB9 validates this before publishing to the manager.
    if checksum != udp_checksum(frame) {
        report.malformed_datagrams += 1;
        return;
    }
    if let Some(scope) = received_scope
        && Some(scope) != lan_scope.map(LanScopeState::scope)
    {
        let acknowledged = retired_lan_receipts
            .filter(|retired| retired.scope == scope)
            .is_some_and(|retired| {
                global.acknowledge_retired_receipt(
                    source,
                    frame,
                    &retired.received,
                    |destination, ack| {
                        send_global_frame(
                            ack_socket,
                            relay,
                            Some(scope),
                            UdpChannel::Primary,
                            ack_queue,
                            destination,
                            broadcast_targets,
                            ack,
                            report,
                        );
                    },
                )
            });
        if !acknowledged {
            report.malformed_datagrams += 1;
        }
        return;
    }
    //541820 demultiplexes the first word before private endpoint lookup;
    //otherwise discovery and Join from unknown sources never reach BB.
    let is_global = frame.get(..2).is_some_and(|bytes| {
        u16::from_le_bytes([bytes[0], bytes[1]]) == global.discriminator()
    });
    let admitted = match lan_scope {
        // No private connections belong to the new match until loading
        // installs gameplay. In particular a late old plain packet must
        // not initialize a fresh private receive sequence during loading.
        Some(LanScopeState::Prepared(_)) => is_global,
        Some(LanScopeState::ContinuationLoading(_)) => is_global && received_scope.is_some(),
        Some(LanScopeState::Active(scope)) if received_scope.is_none() => {
            // A peer may still be loading after we received its100. Its
            // retry stays plain until it promotes the same route. Only
            // reliable progress carrying the exact application scope may
            // reach global dedup/ACK here; never plain ACKs or commands.
            is_global
                && frame.get(2) == Some(&0)
                && frame.get(GLOBAL_HEADER_LEN..).is_some_and(|payload| {
                    LoadingProgressMessage::decode_scoped(payload, scope).is_ok()
                })
        }
        _ => true,
    };
    if !admitted {
        report.malformed_datagrams += 1;
        return;
    }
    if is_global {
        //7B4038..408C stores a zero-port endpoint and the recvfrom port
        //separately;5418FB passes that override to53FCB0.
        let mut endpoint = source;
        endpoint.set_port(0);
        if let Err(error) =
            global.receive(endpoint, source.port(), frame, &mut |destination, ack| {
                send_global_frame(
                    ack_socket,
                    relay,
                    received_scope,
                    UdpChannel::Primary,
                    ack_queue,
                    destination,
                    broadcast_targets,
                    ack,
                    report,
                );
            })
        {
            report.rejected_global += 1;
            report.last_global_rejection = Some(error);
        }
    } else if let Err(error) = connections.receive(source, frame, &mut |endpoint, ack| {
        send_frame(
            ack_socket,
            relay,
            received_scope,
            UdpChannel::Primary,
            ack_queue,
            endpoint,
            ack,
            report,
        );
    }) {
        report.rejected_connections += 1;
        report.last_rejection = Some(error);
    }
}

fn send_global_frame(
    socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    lan_scope: Option<SessionScope>,
    channel: UdpChannel,
    queue: &mut UdpSendQueue,
    destination: GlobalDestination,
    targets: &[SocketAddr],
    frame: &[u8],
    report: &mut UdpServiceReport,
) {
    match destination {
        GlobalDestination::Direct {
            endpoint,
            port_override,
        } => {
            let endpoint = with_port_override(endpoint, port_override);
            send_frame(
                socket, relay, lan_scope, channel, queue, endpoint, frame, report,
            );
        }
        GlobalDestination::Broadcast { port_override } => {
            for &target in targets {
                let endpoint = with_port_override(target, port_override);
                send_frame(
                    socket, relay, lan_scope, channel, queue, endpoint, frame, report,
                );
            }
        }
    }
}

fn send_frame(
    socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    lan_scope: Option<SessionScope>,
    channel: UdpChannel,
    queue: &mut UdpSendQueue,
    endpoint: SocketAddr,
    frame: &[u8],
    report: &mut UdpServiceReport,
) {
    queue.send(
        endpoint,
        frame,
        lan_scope,
        channel,
        report,
        &mut |bytes, endpoint| send_datagram(socket, relay, bytes, endpoint),
    );
}

fn service_send_queue(
    socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    channel: UdpChannel,
    queue: &mut UdpSendQueue,
    report: &mut UdpServiceReport,
) {
    queue.service(channel, report, &mut |bytes, endpoint| {
        send_datagram(socket, relay, bytes, endpoint)
    });
}

fn send_datagram(
    socket: &SocketSet,
    relay: &mut Option<RelayRoute>,
    bytes: &[u8],
    endpoint: SocketAddr,
) -> io::Result<usize> {
    let (destination, result) = if let Some(route) = relay.as_mut() {
        if route.retiring.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Waiting to confirm departure from the previous online match.",
            ));
        }
        let target = if is_broadcast_address(endpoint) {
            vera20k_relay_protocol::BROADCAST
        } else {
            relay_peer_source(endpoint).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "relay destination is not an admitted peer endpoint",
                )
            })?
        };
        let now_ms = route.now_ms();
        route
            .session
            .data_at(target, bytes, now_ms, &mut route.encoded)
            .map_err(relay_io_error)?;
        let destination = route.address;
        let result = socket.send_to(&route.encoded, destination);
        (destination, result)
    } else {
        (endpoint, socket.send_to(bytes, endpoint))
    };
    if let Err(error) = &result
        && error.kind() != io::ErrorKind::WouldBlock
    {
        //7B3DA4 ->7B25E0 clears SO_ERROR on the selected send socket. Keep
        //the original send error, independently of whether clearing succeeds.
        let _ = socket.take_error_for(destination);
    }
    result
}

fn relay_io_error(error: RelayError) -> io::Error {
    let kind = if error == RelayError::Unregistered {
        io::ErrorKind::WouldBlock
    } else {
        io::ErrorKind::InvalidData
    };
    io::Error::new(kind, error)
}

fn record_io_error(
    report: &mut UdpServiceReport,
    channel: UdpChannel,
    operation: UdpIoOperation,
    error: io::Error,
) {
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    if error.kind() == io::ErrorKind::WouldBlock {
        // An asynchronous WS connection/backpressure is not an admission
        // failure. The original protocol owners retain and retry their work.
        if operation == UdpIoOperation::Send {
            report.send_would_block += 1;
        }
        return;
    }
    if report.first_io_error.is_none() {
        report.first_io_error = Some(UdpIoFailure {
            channel,
            operation,
            error,
        });
    }
}

#[cfg(test)]
impl LanUdpTransport {
    /// Delivers an authenticated ordering event as the relay route would.
    pub(super) fn push_ordering_received_for_test(
        &mut self,
        event: vera20k_relay_protocol::OrderEvent,
    ) {
        if let Some(route) = self.lock().relay.as_mut() {
            route.ordering_inbox.push_back(ReceivedOrderEvent {
                event,
                received_at: Instant::now(),
                pack_end: false,
            });
        }
    }
}

#[cfg(all(test, tests_net))]
#[path = "udp_tests.rs"]
mod tests;

#[cfg(all(test, tests_net))]
mod close_tests {
    use super::*;
    use crate::net::lan_messages::{LanMessage, LanMessageKind, LanNamedMessage};
    use crate::net::reliable::{Delivery, LanConnectionConfig, RetryTiming};

    fn paused_bucket() -> u32 {
        0
    }

    fn closing_bucket() -> u32 {
        32
    }

    fn queued_departure() -> (LanUdpTransport, UdpSocket, UdpBindConfig, Vec<u8>) {
        let sink = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        sink.set_nonblocking(true).unwrap();
        let mut wire = LanUdpTransport::bind(
            UdpBindConfig {
                primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            },
            LanConnections::new(
                LanConnectionConfig::default(),
                RetryTiming {
                    retry_delta: 10,
                    max_retries: u32::MAX,
                    timeout: u32::MAX,
                },
            ),
        )
        .unwrap();
        let binds = UdpBindConfig {
            primary: wire.primary_addr().unwrap(),
            alternate: wire.alternate_addr().unwrap(),
        };
        wire.set_broadcast_targets(&[sink.local_addr().unwrap()])
            .unwrap();
        wire.start_io_pump(paused_bucket).unwrap();
        let payload = LanMessage::named(LanNamedMessage::Departure, "ClosingPeer")
            .unwrap()
            .as_bytes()
            .to_vec();
        assert!(wire.global_mut().send(
            &payload,
            GlobalDestination::BROADCAST,
            Delivery::Unreliable,
            0,
        ));
        // No worker scheduling interleaving can cross the retry gate at0.
        // The ordinary App service argument cannot override the worker clock.
        assert_eq!(wire.service(32).sent_datagrams, 0);
        assert_eq!(wire.global().queued_send_count(), 1);
        assert_eq!(
            sink.recv_from(&mut [0; UDP_DATAGRAM_CAPACITY])
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        (wire, sink, binds, payload)
    }

    #[test]
    fn final_service_attempts_departure_before_drop_from_the_original_socket() {
        let (mut wire, sink, binds, payload) = queued_departure();
        let timing = wire.retry_timing();
        let report = wire.service_before_close(closing_bucket);
        assert_eq!(report.sent_datagrams, 1);
        assert!(report.first_io_error.is_none());
        assert!(wire.pump.is_none());

        sink.set_nonblocking(false).unwrap();
        sink.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut datagram = [0; UDP_DATAGRAM_CAPACITY];
        let (length, source) = sink.recv_from(&mut datagram).unwrap();
        assert_eq!(source, binds.primary);
        let frame = &datagram[CHECKSUM_LEN..length];
        assert_eq!(
            u32::from_le_bytes(datagram[..CHECKSUM_LEN].try_into().unwrap()),
            udp_checksum(frame)
        );
        let mut decoded = GlobalChannel::new(GlobalConfig::default(), timing);
        decoded
            .receive(binds.primary, 0, frame, &mut |_, _| {
                panic!("unreliable Departure must not request an ACK")
            })
            .unwrap();
        let received = decoded.pop_received().unwrap();
        assert_eq!(received.payload, payload);
        let departure = LanMessage::decode(&received.payload).unwrap();
        assert_eq!(departure.kind(), LanMessageKind::Departure);
        assert_eq!(departure.name(), "ClosingPeer");

        drop(wire);
        let _primary = UdpSocket::bind(binds.primary).unwrap();
        let _alternate = UdpSocket::bind(binds.alternate).unwrap();
        sink.set_nonblocking(true).unwrap();
        assert_eq!(
            sink.recv_from(&mut datagram).unwrap_err().kind(),
            io::ErrorKind::WouldBlock,
            "terminal Drop must not make another attempt"
        );
    }

    #[test]
    fn ordinary_drop_discards_departure_and_releases_both_sockets() {
        let (wire, sink, binds, _) = queued_departure();
        drop(wire);
        let _primary = UdpSocket::bind(binds.primary).unwrap();
        let _alternate = UdpSocket::bind(binds.alternate).unwrap();
        assert_eq!(
            sink.recv_from(&mut [0; UDP_DATAGRAM_CAPACITY])
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn virtual_bridge_routes_10_200_subnet_only() {
        assert!(is_virtual_net_addr(SocketAddr::from((
            Ipv4Addr::new(10, 200, 0, 1),
            1234
        ))));
        assert!(!is_virtual_net_addr(SocketAddr::from((
            Ipv4Addr::new(10, 20, 0, 1),
            1234
        ))));
        assert!(!is_virtual_net_addr(SocketAddr::from((
            Ipv4Addr::new(192, 168, 1, 10),
            1234
        ))));

        let (out_tx, out_rx) = std::sync::mpsc::sync_channel(8);
        let (in_tx, in_rx) = std::sync::mpsc::sync_channel(8);
        let bridge = Arc::new(VirtualTransportBridge {
            outbound: out_tx,
            inbound: Mutex::new(in_rx),
        });
        let (mut wire, sink, _binds, _) = queued_departure();
        wire.stop_io_pump();
        wire.attach_virtual_bridge(bridge);
        let peer = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 7), DEFAULT_LAN_PORT));
        assert!(wire.lock().primary.virtual_route(peer).is_some());
        assert!(wire.lock().primary.virtual_route(sink.local_addr().unwrap()).is_none());
        let sent = wire.lock().primary.send_to(b"ping", peer).unwrap();
        assert_eq!(sent, 4);
        let pkt = out_rx.try_recv().unwrap();
        assert_eq!(pkt.peer, Ipv4Addr::new(10, 200, 0, 7));
        assert_eq!(pkt.dst_port, DEFAULT_LAN_PORT);
        assert_eq!(pkt.payload, b"ping");
        // An ordinary IPv4 address cannot arrive through the module.
        let mut payload = Vec::new();
        wire.global_mut().service(32, &mut |_, frame| {
            payload.extend_from_slice(&udp_checksum(frame).to_le_bytes());
            payload.extend_from_slice(frame);
        });
        assert!(!payload.is_empty());
        for (peer, rejected) in [(Ipv4Addr::LOCALHOST, 1), (pkt.peer, 0)] {
            in_tx.send(VirtualPacket {
                peer,
                src_port: DEFAULT_LAN_PORT,
                dst_port: DEFAULT_LAN_PORT,
                payload: payload.clone(),
            }).unwrap();
            assert_eq!(wire.service(32).malformed_datagrams, rejected);
        }
        assert_eq!(wire.global().queued_receive_count(), 1);
        assert_eq!(wire.global().peek_received(0).unwrap().source, peer);
        wire.detach_virtual_bridge();
        // Check the selected socket without sending a packet to a private LAN.
        let io = wire.lock();
        assert!(io.primary.virtual_route(peer).is_none());
        assert!(io.primary.socket_for(peer).is_ok());
    }

    #[test]
    fn switching_bridges_retires_only_traffic_that_would_change_routes() {
        let (mut wire, sink, _, _) = queued_departure();
        wire.stop_io_pump();
        let plain = sink.local_addr().unwrap();
        let virtual_peer = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 7), DEFAULT_LAN_PORT));
        let (outbound, _out) = std::sync::mpsc::sync_channel(8);
        let (_in, inbound) = std::sync::mpsc::sync_channel(8);
        let bridge = Arc::new(VirtualTransportBridge {
            outbound,
            inbound: Mutex::new(inbound),
        });
        for attach in [true, false] {
            let before = {
                let mut io = wire.lock();
                if attach {
                    io.connections.add_peer(1, plain).unwrap();
                    assert!(io.global.send(b"plain", GlobalDestination::direct(plain), Delivery::Reliable, 0));
                }
                io.connections.add_peer(2, virtual_peer).unwrap();
                assert!(io.global.send(
                    b"queued", GlobalDestination::direct(virtual_peer), Delivery::Reliable, 0,
                ));
                let queued = |endpoint| PendingDatagram {
                    endpoint,
                    bytes: [0; UDP_DATAGRAM_CAPACITY],
                    length: 0,
                    failed_attempts: 0,
                };
                if attach {
                    io.primary_send.pending.push_back(queued(plain));
                }
                io.primary_send.pending.push_back(queued(virtual_peer));
                io.alternate_send.pending.push_back(queued(virtual_peer));
                io.global.next_send_sequence()
            };
            if attach {
                wire.attach_virtual_bridge(bridge.clone());
            } else {
                wire.detach_virtual_bridge();
            }
            let io = wire.lock();
            assert_eq!(io.global.next_send_sequence(), before);
            // The pending broadcast and ordinary direct send both survive.
            assert_eq!(io.global.queued_send_count(), 2);
            assert_eq!(io.connections.peers().collect::<Vec<_>>(), vec![(1, plain)]);
            assert_eq!(io.primary_send.pending.len(), 1);
            assert_eq!(io.primary_send.pending[0].endpoint, plain);
            assert!(io.alternate_send.pending.is_empty());
        }
    }
}
