//! One released client's side of `tools/relay_compat.py`.
//!
//! The tool builds this file against a release's own `vera20k-relay-protocol`
//! and runs it against a loopback relay built from the checkout. It reads by
//! Pull, never by push or Pause, and sends its batches the way its release
//! does: by UPLINK from the adaptive transport on (spec
//! `services/relay/adaptive-transport/spec.md`), which no older relay reads.
//!
//! Three players are signed. Player 2 reaches the relay and falls silent, as a
//! game does that crashes while it loads. After `LOADING_SILENCE_MS` (60 s) the
//! relay starts the match without it. Player 2 then comes back as a new process
//! on a fresh ticket, reads the stream from its first record, sends a batch and
//! falls silent for good. Player 1 sends a batch and leaves. Ten minutes after
//! player 2's last packet (`ABSENT_MS`) the relay removes it with the departure
//! it writes for silence. Player 0 must read, by Pull, every record up to that
//! one: both batches, player 1's departure and the frame ends.
//! A released game drops a datagram it cannot decode and pulls the same record
//! again, so an unreadable record stalls it here as it would in a match.
//! Every Pull reply starts with a Status, and a client that cannot read one
//! never sees its match start, so an unreadable Status fails at once.
//! The key below is public fixture data only.
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vera20k_relay_protocol::{
    ClientSession, MAX_DATAGRAM, OrderEntry, OrderError, OrderEvent, OrderingCertificate,
    SecretKey, ServerEvent, Ticket, derive_packet_key,
};

type Result<T> = std::result::Result<T, String>;

const CRASHES: u8 = 2;
// Envelope v3 (bandwidth-compaction spec §6.1): `hdr` is version 3 in bits
// 5..7 and kind control (4) in bits 0..4, the payload starts after 9 bytes, and
// a control payload's first byte 1 is a Status.
const CONTROL_HDR: (usize, u8) = (0, 3 << 5 | 4);
const PAYLOAD_KIND: (usize, u8) = (9, 1);
const BATCH: &[u8] = b"relay-compat-v1";
const DEADLINE: Duration = Duration::from_secs(780);
// A ticket lasts at most 300 s. A game renews it halfway.
const TICKET_SECONDS: u64 = 240;
const RENEWAL: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Record {
    Frame(u32),
    Batch(u32, u8, u64),
    Departure(u32, u8),
}

/// The signed match on the relay at `address`.
struct Match {
    address: SocketAddrV4,
    key: SecretKey,
    room: [u8; 16],
    certificate: Vec<u8>,
    deadline: Instant,
}

/// What one player has read of the stream.
#[derive(Default)]
struct Stream {
    records: BTreeMap<u64, Record>,
    // Records but frame ends, in arrival order.
    events: Vec<(u64, Record)>,
    // Every record before this one is here.
    read: u64,
    undecodable: usize,
}

impl Stream {
    fn add(&mut self, sequence: u64, record: Record) -> Result<()> {
        match self.records.insert(sequence, record) {
            None if !matches!(record, Record::Frame(_)) => self.events.push((sequence, record)),
            Some(before) if before != record => return Err(format!("record_{sequence}_changed")),
            _ => {}
        }
        while self.records.contains_key(&self.next()) {
            self.read += 1;
        }
        Ok(())
    }

    fn next(&self) -> u64 {
        self.read + 1
    }

    /// Where the stream read so far has a record `wanted` accepts.
    fn find(&self, wanted: impl Fn(Record) -> bool) -> Option<u64> {
        self.events
            .iter()
            .find(|&&(sequence, record)| sequence <= self.read && wanted(record))
            .map(|&(sequence, _)| sequence)
    }

    fn batch_of(&self, player: u8) -> bool {
        self.find(|record| matches!(record, Record::Batch(_, source, 1) if source == player))
            .is_some()
    }
}

struct Peer {
    socket: UdpSocket,
    client: ClientSession,
    stream: Stream,
    submitted: bool,
    left: bool,
    // The session's monotonic millisecond clock starts here.
    epoch: Instant,
}

impl Peer {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn send(&self, bytes: &[u8]) -> Result<()> {
        match self.socket.send(bytes) {
            Ok(sent) if sent == bytes.len() => Ok(()),
            _ => Err("send".into()),
        }
    }

    fn packet(&self) -> Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; MAX_DATAGRAM + 1];
        match self.socket.recv(&mut bytes) {
            Ok(length) if length <= MAX_DATAGRAM => {
                bytes.truncate(length);
                Ok(Some(bytes))
            }
            Ok(_) => Err("oversize_packet".into()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(_) => Err("receive".into()),
        }
    }

    /// Reads every waiting datagram and returns the ready mask if one came.
    fn service(&mut self) -> Result<Option<u32>> {
        let mut ready = None;
        while let Some(packet) = self.packet()? {
            let now_ms = self.now_ms();
            let event = self.client.receive_at(&packet, now_ms);
            if is_status(&packet)
                && !matches!(event, Ok(ServerEvent::Ordering(OrderEvent::Status(_))))
            {
                return Err("undecodable_status".into());
            }
            let events = match event {
                Ok(ServerEvent::OrderingPack(events)) => events
                    .into_iter()
                    .map(|event| Ok(ServerEvent::Ordering(event)))
                    .collect(),
                event => vec![event],
            };
            for event in events {
                match event {
                    Ok(ServerEvent::Ordering(OrderEvent::Entry(entry))) => {
                        if let Some((sequence, record)) = record(&entry) {
                            self.stream.add(sequence, record)?;
                        }
                    }
                    Ok(ServerEvent::Ordering(OrderEvent::Ready { ready_mask, .. })) => {
                        ready = Some(ready_mask)
                    }
                    Ok(ServerEvent::Ordering(OrderEvent::Left)) => self.left = true,
                    // Pull answers this until the relay starts without player 2.
                    Ok(ServerEvent::Ordering(OrderEvent::Error {
                        code: OrderError::NotStarted,
                        ..
                    })) => {}
                    Ok(ServerEvent::Ordering(OrderEvent::Error { code, .. })) => {
                        return Err(format!("ordering_error_{code:?}"));
                    }
                    Ok(_) => {}
                    Err(_) => self.stream.undecodable += 1,
                }
            }
        }
        Ok(ready)
    }

    /// Sends Ready, as a game does, until the relay counts `players` ready.
    fn ready(&mut self, game: &Match, players: u32) -> Result<()> {
        let mut bytes = Vec::new();
        let mut retry_at = Instant::now();
        while !self
            .service()?
            .is_some_and(|ready| ready & players == players)
        {
            if Instant::now() >= retry_at {
                let now_ms = self.now_ms();
                self.client
                    .configure_ordering_at(&game.certificate, [7; 32], now_ms, &mut bytes)
                    .map_err(|_| "configure")?;
                self.send(&bytes)?;
                retry_at = Instant::now() + Duration::from_millis(50);
            }
            step(game.deadline, "configure_timeout")?;
        }
        Ok(())
    }

    /// The relay refuses a batch until the start.
    fn submit(&mut self) -> Result<()> {
        self.client
            .seal_ordering_batch(BATCH)
            .map_err(|_| "submit")?;
        self.submitted = true;
        Ok(())
    }

    /// Asks for the next records. The session itself sends a batch and its
    /// retries, and keeps a player who sent one subscribed.
    fn pull(&mut self) -> Result<()> {
        let mut bytes = Vec::new();
        let now_ms = self.now_ms();
        if self.submitted && self.client.poll_uplink(now_ms, &mut bytes) {
            self.send(&bytes)?;
        }
        self.client
            .pull_ordering_at(self.stream.next(), now_ms, &mut bytes)
            .map_err(|_| "pull")?;
        self.send(&bytes)
    }

    fn leave(&mut self) -> Result<()> {
        let mut bytes = Vec::new();
        let now_ms = self.now_ms();
        self.client
            .leave_ordering_at(now_ms, &mut bytes)
            .map_err(|_| "leave")?;
        self.send(&bytes)
    }
}

fn is_status(packet: &[u8]) -> bool {
    packet.get(CONTROL_HDR.0) == Some(&CONTROL_HDR.1)
        && packet.get(PAYLOAD_KIND.0) == Some(&PAYLOAD_KIND.1)
}

fn record(entry: &OrderEntry) -> Option<(u64, Record)> {
    match *entry {
        OrderEntry::FrameEnd {
            sequence, frame, ..
        } => Some((sequence, Record::Frame(frame))),
        OrderEntry::Batch {
            sequence,
            frame,
            source,
            batch_id,
            ..
        } => Some((sequence, Record::Batch(frame, source, batch_id))),
        OrderEntry::Departure {
            sequence,
            frame,
            source,
            ..
        } => Some((sequence, Record::Departure(frame, source))),
        // Pause, Rate and Desync records never occur in this match.
        _ => None,
    }
}

fn step(deadline: Instant, stage: &str) -> Result<()> {
    if Instant::now() >= deadline {
        return Err(stage.into());
    }
    std::thread::sleep(Duration::from_millis(2));
    Ok(())
}

fn seconds() -> Result<u64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    Ok(now.map_err(|_| "clock")?.as_secs())
}

/// A new session for `source` on a fresh ticket.
fn connect(game: &Match, source: u8) -> Result<Peer> {
    let mut player = game.room;
    player[0] ^= source + 1;
    let expires = seconds()? + TICKET_SECONDS;
    let mut nonce = game.room;
    nonce[15] ^= source + 1;
    nonce[..8].copy_from_slice(&expires.to_le_bytes());
    let ticket = Ticket {
        room: game.room,
        player,
        source,
        generation: 1,
        nonce,
        expires,
    }
    .sign(&game.key)
    .map_err(|_| "ticket")?;
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| "bind")?;
    socket.connect(game.address).map_err(|_| "connect")?;
    socket.set_nonblocking(true).map_err(|_| "nonblocking")?;
    let client = ClientSession::new(
        &ticket,
        *derive_packet_key(&game.key, &ticket).expose_for_https(),
        [89; 32],
    )
    .map_err(|_| "client")?;
    let mut peer = Peer {
        socket,
        client,
        stream: Stream::default(),
        submitted: false,
        left: false,
        epoch: Instant::now(),
    };
    let mut bytes = Vec::new();
    peer.client
        .probe_at(peer.now_ms(), &mut bytes)
        .map_err(|_| "probe")?;
    peer.send(&bytes)?;
    loop {
        if let Some(packet) = peer.packet()? {
            let now_ms = peer.now_ms();
            match peer
                .client
                .receive_at(&packet, now_ms)
                .map_err(|_| "handshake_decode")?
            {
                ServerEvent::Challenge(cookie) => {
                    let cookie = cookie.to_vec();
                    peer.client
                        .confirm_at(&cookie, now_ms, &mut bytes)
                        .map_err(|_| "confirm")?;
                    peer.send(&bytes)?;
                }
                ServerEvent::Ready => return Ok(peer),
                _ => return Err("handshake_event".into()),
            }
        }
        step(game.deadline, "handshake_timeout")?;
    }
}

fn run(started: Instant) -> Result<String> {
    let deadline = started + DEADLINE;
    let address: SocketAddrV4 = std::env::args()
        .nth(1)
        .ok_or("address_argument")?
        .parse()
        .map_err(|_| "ipv4_address_argument")?;
    if !address.ip().is_loopback() {
        return Err("loopback_only".into());
    }
    let room = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_nanos()
        .to_le_bytes();
    let key = SecretKey::new([73; 32]); // PUBLIC loopback fixture key.
    // A VO1C certificate parsed from its layout (room, LE mask, LE Hz, LE expiry,
    // a placeholder HMAC that signing replaces) rather than built as a struct, so
    // this builds against releases whose certificate has fewer fields.
    let mut layout = b"VO1C".to_vec();
    layout.extend_from_slice(&room);
    layout.extend_from_slice(&0b111u32.to_le_bytes());
    layout.extend_from_slice(&45u16.to_le_bytes());
    layout.extend_from_slice(&(seconds()? + 2 * DEADLINE.as_secs()).to_le_bytes());
    layout.extend_from_slice(&[0; 32]);
    let certificate = OrderingCertificate::parse(&layout)
        .and_then(|certificate| certificate.sign(&key))
        .map_err(|_| "certificate")?;
    let game = Match {
        address,
        key,
        room,
        certificate,
        deadline,
    };
    // Player 2's game is gone before it was ever ready.
    drop(connect(&game, CRASHES)?);
    let mut stays = connect(&game, 0)?;
    let mut leaves = connect(&game, 1)?;
    stays.ready(&game, 0b001)?;
    leaves.ready(&game, 0b011)?;
    // Player 2's second process, with the records it has to read before it plays.
    let mut returns: Option<(Peer, u64)> = None;
    let mut returned = None;
    let mut pull_at = Instant::now();
    let mut leave_at = Instant::now();
    let end = loop {
        // The others keep pulling before the start too, so neither is silent.
        if Instant::now() >= pull_at {
            for peer in [&mut stays, &mut leaves]
                .into_iter()
                .chain(returns.as_mut().map(|(peer, _)| peer))
                .filter(|peer| !peer.left)
            {
                peer.pull()?;
            }
            pull_at = Instant::now() + Duration::from_millis(50);
        }
        stays.service()?;
        leaves.service()?;
        if returns.is_none() && returned.is_none() && stays.stream.read > 0 {
            let mut peer = connect(&game, CRASHES)?;
            peer.ready(&game, 1 << CRASHES)?;
            returns = Some((peer, stays.stream.read));
        }
        if let Some((mut peer, begun)) = returns.take() {
            peer.service()?;
            if !peer.submitted && peer.stream.read >= begun {
                peer.submit()?;
            }
            if peer.stream.batch_of(CRASHES) {
                returned = Some(peer.stream);
            } else {
                returns = Some((peer, begun));
            }
        }
        if !leaves.submitted && leaves.stream.batch_of(CRASHES) {
            leaves.submit()?;
        }
        if leaves.stream.batch_of(1) && !leaves.left && Instant::now() >= leave_at {
            leaves.leave()?;
            leave_at = Instant::now() + Duration::from_millis(500);
        }
        if stays.epoch.elapsed() >= RENEWAL {
            let mut renewed = connect(&game, 0)?;
            renewed.ready(&game, 0b001)?;
            renewed.stream = std::mem::take(&mut stays.stream);
            stays = renewed;
        }
        let silenced = |record| matches!(record, Record::Departure(_, CRASHES));
        if let Some(end) = stays.stream.find(silenced) {
            break end;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "stalled_at_record_{}_after_{}_undecodable_datagrams",
                stays.stream.next(),
                stays.stream.undecodable
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let batches = stays.stream.batch_of(1) && stays.stream.batch_of(CRASHES);
    let left = |record| matches!(record, Record::Departure(_, 1));
    let left = stays.stream.find(left).is_some();
    if !batches || !left {
        return Err(format!("missing_records_batches_{batches}_left_{left}"));
    }
    let records = &stays.stream.records;
    for other in [Some(&leaves.stream), returned.as_ref()]
        .into_iter()
        .flatten()
    {
        if other
            .records
            .range(..=end)
            .any(|(sequence, record)| records.get(sequence) != Some(record))
        {
            return Err("players_read_different_records".into());
        }
    }
    let mut leave_at = Instant::now();
    while !stays.left {
        if Instant::now() >= leave_at {
            stays.leave()?;
            leave_at = Instant::now() + Duration::from_millis(500);
        }
        stays.service()?;
        step(deadline, "leave_timeout")?;
    }
    Ok(format!(
        "\"records\":{end},\"undecodable\":{}",
        stays.stream.undecodable
    ))
}

fn main() {
    let started = Instant::now();
    match run(started) {
        Ok(detail) => println!(
            "{{\"ok\":true,{detail},\"elapsed_ms\":{}}}",
            started.elapsed().as_millis()
        ),
        Err(stage) => {
            println!(
                "{{\"ok\":false,\"stage\":\"{stage}\",\"elapsed_ms\":{}}}",
                started.elapsed().as_millis()
            );
            std::process::exit(1);
        }
    }
}
