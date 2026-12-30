//! Regional relay federation. The lobby homes each player on a nearby relay.
//! Every relay seals its own players' commands at the shared frame deadlines
//! and sends those contributions to the other relays of the match; each then
//! emits the same merged stream to its own players. An own command waits one
//! way to the farthest relay instead of a round trip to one central relay.
//! Player DATA crosses the same links. Pacing is federated: the others
//! forward their players' pace reports to the coordinator, whose rate changes
//! reach them as entries in frame order. So are pause and game speed
//! ([`controls`]) and checksums: the others forward their players' reports, and only
//! the coordinator compares them and decides a desync. Every relay tells
//! every other when it last heard its players, so each can name a silent
//! one to its own (README "Silence").

use super::*;

mod controls;
mod outcome;
pub(super) use controls::Controls;
use controls::{CONTROLS_KIND, LinkControls};
pub(super) use outcome::Terminal;
pub use outcome::{FEDERATION_LOST, FederationOutcome};

pub const MAX_FEDERATED_RELAYS: usize = 6;
const ROSTER_MAGIC: &[u8; 4] = b"VO1F";
const ROSTER_HEADER: usize = 21;
const ROSTER_ENTRY: usize = 10;
const ROSTER_WRAP: usize = 80;
const WRAP_DOMAIN: &[u8] = b"VERA20k relay federation wrap v1\0";
const ADJUDICATED_DOMAIN: &[u8] = b"VERA20k relay adjudicated federation roster v1\0";
const ROSTER_DOMAIN: &[u8] = b"VERA20k relay federation roster v1\0";
// The magic's digit, `VF<digit>L`, carries the link version and the marking
// together: this version is VF1L unmarked and VF2L marked. Bump the version
// whenever the layout or meaning of an existing link kind changes: the FRAME
// header and its entries, a coordinator control batch, DATA, PACE, CHECKSUM or
// SILENCE. A bump moves both magics to digits no build has used (VF3L and VF4L
// next; docs/en/lobby-protocol.md names the marked one), so no two versions share
// a digit. A relay refuses a packet it cannot read: one refused FRAME stalls
// the merged stream, and refused reports leave desyncs and slow players
// unnoticed. Only a new kind whose loss changes no result needs no bump;
// SILENCE_KIND was one, as an older relay only leaves that silence untold. Nor
// does a control batch sent only once every other relay has said it reads it:
// CONTROLS_KIND says so of SPEED_BATCH, PAUSE_BATCH and RESUME_BATCH. The
// 32-byte link header and LINK_DOMAIN stay the same in every version, so a
// relay authenticates another version's packet and refuses the startup.
const LINK_DOMAIN: &[u8] = b"VERA20k relay federation link v1\0";
const LINK_MAGIC: &[u8; 4] = b"VF1L";
const MARKED_LINK_MAGIC: &[u8; 4] = b"VF2L";
// They differ only in the digit: is_link_packet knows both by the rest.
const _: () = assert!(
    LINK_MAGIC[0] == MARKED_LINK_MAGIC[0]
        && LINK_MAGIC[1] == MARKED_LINK_MAGIC[1]
        && LINK_MAGIC[2] != MARKED_LINK_MAGIC[2]
        && LINK_MAGIC[3] == MARKED_LINK_MAGIC[3]
);
const LINK_HEADER: usize = 32;
const FRAME_KIND: u8 = 0;
const CANCEL_START: u8 = 1;
// Marked-link FRAME flags. A pre-start or roomless link cannot renew a running
// match.
const MATCH_FAILED: u8 = 2;
const MATCH_STARTED: u8 = 4;
// Link packets go out at least every 50 ms; a coordinator this quiet is gone.
const COORDINATOR_SILENCE_MS: u64 = 10_000;
const DATA_KIND: u8 = 1;
// A follower's players' latest pace reports, for the coordinator.
const PACE_KIND: u8 = 2;
const PACE_FORWARD_MS: u64 = 500;
// source, pace, LE frames run u16, LE tick cost u32 (0: none), LE age u32.
const PACE_FORWARD_ENTRY: usize = 12;
// A follower's players' checksum reports, for the coordinator: source,
// LE sample frame u32, LE checksum u32.
const CHECKSUM_KIND: u8 = 3;
const CHECKSUM_FORWARD_ENTRY: usize = 9;
// Reports a follower holds for one link pass; 64 fit one link datagram.
pub(super) const FORWARD_CHECKSUMS: usize = 64;
// VERA: every relay tells every other when it last heard its active players
// (README "Silence"): source, LE age u32. A relay that never sends this
// kind, an older one, has its players' silence left untold.
const SILENCE_KIND: u8 = 4;
const SILENCE_FORWARD_MS: u64 = 500;
const SILENCE_ENTRY: usize = 5;
// VERA: with each silence report, every relay tells every other which of its
// active players it names as unable to keep up (README "Behind"): LE sources
// u32. A relay that never sends this kind, an older one, leaves its players'
// lag untold.
const BEHIND_KIND: u8 = 5;
const FRAME_HEADER: usize = 86;
const ENTRY_HEADER: usize = 15;
// A seal sends at once; this only paces startup, acks and clock samples.
const LINK_INTERVAL_MS: u64 = 50;
// A packet carrying entries goes out twice, so one lost datagram costs no
// frame. A bare seal goes once: the next seal, one frame later, covers it.
const LINK_COPIES: usize = 2;
const LINK_PACKETS: usize = 4;
// Entries go again once their acknowledgement is overdue: a round trip, the
// link interval within which the peer sends it, and as much again for jitter.
const RESEND_MARGIN_MS: u64 = 2 * LINK_INTERVAL_MS;
const CLOCK_SAMPLES: usize = 32;
// Before the coordinator has a round trip to every relay.
const UNMEASURED_LINK_MS: u64 = 500;

pub(crate) const fn roster_len(relays: usize) -> usize {
    ROSTER_HEADER + relays * (ROSTER_ENTRY + ROSTER_WRAP)
}

pub(crate) fn is_roster_len(length: usize) -> bool {
    (2..=MAX_FEDERATED_RELAYS).any(|relays| roster_len(relays) == length)
}

/// A link packet of any link version.
pub(crate) fn is_link_packet(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..2] == LINK_MAGIC[..2] && bytes[3] == LINK_MAGIC[3]
}

/// Layout shared with the lobby (docs/en/lobby-protocol.md): `VO1F`, room UUID16, relay
/// count, then per relay IPv4, LE port and LE source mask. Per relay follow a
/// 16-byte nonce, the 32-byte link key XORed with HMAC(relay key, wrap domain,
/// room, nonce) and HMAC(relay key, roster domain, table, index, nonce,
/// wrapped). A relay finds itself as the one entry its own key authenticates.
pub(crate) fn roster_table(
    bytes: &[u8],
) -> Result<([u8; 16], Vec<(SocketAddrV4, u32)>), RelayError> {
    if bytes.len() < ROSTER_HEADER || &bytes[..4] != ROSTER_MAGIC {
        return Err(RelayError::Malformed);
    }
    let count = usize::from(bytes[20]);
    if !(2..=MAX_FEDERATED_RELAYS).contains(&count) || bytes.len() != roster_len(count) {
        return Err(RelayError::Malformed);
    }
    let mut relays: Vec<(SocketAddrV4, u32)> = Vec::with_capacity(count);
    let mut union = 0;
    for entry in
        bytes[ROSTER_HEADER..ROSTER_HEADER + count * ROSTER_ENTRY].chunks_exact(ROSTER_ENTRY)
    {
        let endpoint = SocketAddrV4::new(
            Ipv4Addr::new(entry[0], entry[1], entry[2], entry[3]),
            u16::from_le_bytes([entry[4], entry[5]]),
        );
        let sources = read_u32(entry, 6)?;
        if sources == 0
            || sources >> MAX_PEERS != 0
            || union & sources != 0
            || endpoint.port() == 0
            || relays.iter().any(|(other, _)| *other == endpoint)
        {
            return Err(RelayError::Malformed);
        }
        union |= sources;
        relays.push((endpoint, sources));
    }
    Ok((field(bytes, 4)?, relays))
}

fn wrap_stream(key: &SecretKey, room: &[u8; 16], nonce: &[u8]) -> [u8; 32] {
    let mut mac = key.mac(WRAP_DOMAIN, room);
    mac.update(nonce);
    mac.finalize().into_bytes().into()
}

fn wrap_tag(
    key: &SecretKey,
    domain: &[u8],
    table: &[u8],
    index: u8,
    nonce: &[u8],
    wrapped: &[u8],
) -> HmacSha256 {
    let mut mac = key.mac(domain, table);
    mac.update(&[index]);
    mac.update(nonce);
    mac.update(wrapped);
    mac
}

/// The lobby's roster signing, for tests. Relay keys never reach clients; the
/// coordinator is the first relay.
#[cfg(any(test, feature = "test-support"))]
pub fn sign_federation_roster(
    room: [u8; 16],
    relays: &[(SocketAddrV4, u32, &SecretKey)],
    link: &SecretKey,
) -> Result<Vec<u8>, RelayError> {
    let count = relays.len();
    let mut bytes = Vec::with_capacity(roster_len(count));
    bytes.extend_from_slice(ROSTER_MAGIC);
    bytes.extend_from_slice(&room);
    bytes.push(u8::try_from(count).map_err(|_| RelayError::Malformed)?);
    for (endpoint, sources, _) in relays {
        bytes.extend_from_slice(&endpoint.ip().octets());
        bytes.extend_from_slice(&endpoint.port().to_le_bytes());
        bytes.extend_from_slice(&sources.to_le_bytes());
    }
    let table = bytes.clone();
    for (index, (_, _, key)) in relays.iter().enumerate() {
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(|_| RelayError::EntropyUnavailable)?;
        let stream = wrap_stream(key, &room, &nonce);
        let wrapped: Vec<u8> = link.0.iter().zip(stream).map(|(a, b)| a ^ b).collect();
        let tag = wrap_tag(key, ROSTER_DOMAIN, &table, index as u8, &nonce, &wrapped)
            .finalize()
            .into_bytes();
        bytes.extend_from_slice(&nonce);
        bytes.extend_from_slice(&wrapped);
        bytes.extend_from_slice(&tag);
    }
    roster_table(&bytes)?;
    Ok(bytes)
}

/// What a relay tells its peers about its own part of the match.
pub(super) struct LinkView {
    pub ready: u32,
    pub agreement: [u8; 32],
    pub cancelled: bool,
    pub adjudicated_flags: u8,
    pub starts_at: Option<u64>,
    pub sealed: u32,
    // A follower's forwarded pace reports, encoded.
    pub paces: Vec<u8>,
    // A follower's players' checksum reports since its last pass.
    pub checksums: Vec<(u8, u32, u32)>,
    // When this relay last heard its players, encoded.
    pub silence: Vec<u8>,
    // Its players named as unable to keep up, sent with `silence`.
    pub behind: u32,
}

struct Link {
    index: u8,
    endpoint: SocketAddrV4,
    sources: u32,
    sent: u64,
    received: ReplayWindow,
    // Our contributions this relay holds; theirs we hold.
    acked: u64,
    inbox_next: u64,
    // Our first contribution not yet sent, and (end, time) of each send of
    // entries this relay has not acknowledged.
    sent_next: u64,
    flights: VecDeque<(u64, u64)>,
    // Silent past a player's limit after the start; its sources departed.
    lost: bool,
    // It reports when it last heard its players.
    reports_silence: bool,
    // Its players it last named as unable to keep up.
    behind: u32,
    // Its players' part in pause and speed, unless it is an older relay.
    controls: Option<LinkControls>,
    // FRAME packets heard before that.
    frames_unreported: u32,
    sealed: u32,
    ready: u32,
    agreement: [u8; 32],
    cancelled: bool,
    start_at: u64,
    // Local receipt time of marked-link proof the sender still has this started
    // match.
    heard_started: Option<u64>,
    // Their latest send time and when it arrived, echoed for clock samples.
    echo: Option<(u64, u64)>,
    // The latest of our send times it echoed: until then it heard this relay,
    // and this relay has heard so.
    echoed_ms: u64,
    // (round trip, their clock minus ours), best sample wins.
    samples: Vec<(u64, i64)>,
    next_sample: usize,
    last_sent: Option<(u64, u32)>,
}

impl Link {
    fn best_sample(&self) -> Option<(u64, i64)> {
        self.samples.iter().copied().min_by_key(|&(rtt, _)| rtt)
    }

    /// The coordinator's start on this relay's clock, once both are known.
    fn local_start(&self) -> Option<u64> {
        let (_, offset) = self.best_sample().filter(|_| self.start_at != 0)?;
        Some((i128::from(self.start_at) - i128::from(offset)).max(0) as u64)
    }
}

pub(crate) struct Federation {
    roster: Vec<u8>,
    room: [u8; 16],
    own: u8,
    local: u32,
    // The marked link is selected by the authenticated wrap tag, opaque to
    // released games.
    adjudicated: bool,
    peer_failed: bool,
    link: SecretKey,
    links: Vec<Link>,
    // This relay's sealed contributions, (frame, encoded entry), from `outbox_base`.
    outbox: VecDeque<(u32, Vec<u8>)>,
    outbox_base: u64,
    // When a follower last moved its start toward the coordinator's.
    slewed_ms: u64,
    // When a follower last forwarded its players' pace reports.
    paces_sent_ms: Option<u64>,
    // When this relay last told the others when it heard its players.
    silence_sent_ms: Option<u64>,
    // When this relay last sent CONTROLS_KIND, and whether it has news.
    controls_sent_ms: Option<u64>,
    controls_due: bool,
    // A contribution waits for no seal: FRAME packets go on the next pass.
    flush: bool,
}

impl Federation {
    /// Admission verifies the roster and that the ticket's player is homed here.
    pub(crate) fn admit(
        key: &SecretKey,
        roster: &[u8],
        ticket: &Ticket,
        outcomes_enabled: bool,
    ) -> Result<Self, RelayError> {
        let (room, relays) = roster_table(roster)?;
        if room != ticket.room {
            return Err(RelayError::Authentication);
        }
        let table = &roster[..ROSTER_HEADER + relays.len() * ROSTER_ENTRY];
        let wraps = &roster[table.len()..];
        let mut own = None;
        for (index, wrap) in wraps.chunks_exact(ROSTER_WRAP).enumerate() {
            let verifies = |domain| {
                wrap_tag(key, domain, table, index as u8, &wrap[..16], &wrap[16..48])
                    .verify_slice(&wrap[48..])
                    .is_ok()
            };
            let adjudicated = outcomes_enabled && relays.len() >= 3 && verifies(ADJUDICATED_DOMAIN);
            if adjudicated || verifies(ROSTER_DOMAIN) {
                if own.is_some() {
                    return Err(RelayError::Authentication);
                }
                own = Some((index, adjudicated));
            }
        }
        let (own, adjudicated) = own.ok_or(RelayError::Authentication)?;
        if relays[own].1 & (1 << ticket.source) == 0 {
            return Err(RelayError::Authentication);
        }
        let wrap = &wraps[own * ROSTER_WRAP..][..ROSTER_WRAP];
        let stream = wrap_stream(key, &room, &wrap[..16]);
        let mut link = [0; 32];
        for (byte, (wrapped, mask)) in link.iter_mut().zip(wrap[16..48].iter().zip(stream)) {
            *byte = wrapped ^ mask;
        }
        let links = relays
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != own)
            .map(|(index, &(endpoint, sources))| Link {
                index: index as u8,
                endpoint,
                sources,
                sent: 0,
                received: ReplayWindow::default(),
                acked: 0,
                inbox_next: 0,
                sent_next: 0,
                flights: VecDeque::new(),
                lost: false,
                reports_silence: false,
                behind: 0,
                controls: None,
                frames_unreported: 0,
                sealed: 0,
                ready: 0,
                agreement: [0; 32],
                cancelled: false,
                start_at: 0,
                heard_started: None,
                echo: None,
                echoed_ms: 0,
                samples: Vec::with_capacity(CLOCK_SAMPLES),
                next_sample: 0,
                last_sent: None,
            })
            .collect();
        Ok(Self {
            roster: roster.to_vec(),
            room,
            own: own as u8,
            local: relays[own].1,
            adjudicated,
            peer_failed: false,
            link: SecretKey::new(link),
            links,
            outbox: VecDeque::new(),
            outbox_base: 0,
            slewed_ms: 0,
            paces_sent_ms: None,
            silence_sent_ms: None,
            controls_sent_ms: None,
            controls_due: false,
            flush: false,
        })
    }

    /// Every admission to a room must carry the room's exact roster.
    pub(crate) fn admits(&self, roster: &[u8], source: u8) -> bool {
        self.roster == roster && self.local & (1 << source) != 0
    }

    fn link_magic(&self) -> &'static [u8; 4] {
        if self.adjudicated {
            MARKED_LINK_MAGIC
        } else {
            LINK_MAGIC
        }
    }

    pub(super) fn local(&self) -> u32 {
        self.local
    }

    /// The sources the roster homes on any of its relays.
    pub(super) fn sources(&self) -> u32 {
        self.links
            .iter()
            .fold(self.local, |mask, link| mask | link.sources)
    }

    /// Sources homed on the other relays that report their players' silence.
    pub(super) fn reporting_silence(&self) -> u32 {
        self.links
            .iter()
            .filter(|link| link.reports_silence)
            .fold(0, |mask, link| mask | link.sources)
    }

    /// VERA: the other relays' players they last named as unable to keep up
    /// (README "Behind").
    pub(super) fn reported_behind(&self) -> u32 {
        self.links.iter().fold(0, |mask, link| mask | link.behind)
    }

    /// The first roster relay starts the match and decides its rate.
    pub(super) fn is_coordinator(&self) -> bool {
        self.own == 0
    }

    pub(super) fn contribute(&mut self, frame: u32, source: u8, batch_id: u64, opaque: &[u8]) {
        let mut entry = Vec::with_capacity(ENTRY_HEADER + opaque.len());
        entry.extend_from_slice(&frame.to_le_bytes());
        entry.push(source);
        entry.extend_from_slice(&batch_id.to_le_bytes());
        entry.extend_from_slice(&(opaque.len() as u16).to_le_bytes());
        entry.extend_from_slice(opaque);
        self.outbox.push_back((frame, entry));
    }

    /// A frame is complete once every relay still linked has sealed it.
    pub(super) fn merged_through(&self, sealed: u32) -> u32 {
        self.links
            .iter()
            .filter(|link| !link.lost)
            .map(|link| link.sealed)
            .fold(sealed, u32::min)
    }

    /// Remote readiness counts only under the same startup agreement.
    pub(super) fn ready(&self, local_ready: u32, agreement: &[u8; 32]) -> u32 {
        self.links
            .iter()
            .filter(|link| link.agreement == *agreement)
            .fold(local_ready & self.local, |mask, link| mask | link.ready)
    }

    /// The slowest measured round trip to another relay still linked.
    fn slowest_round_trip(&self) -> Option<u64> {
        self.links
            .iter()
            .filter(|link| !link.lost)
            .map(|link| {
                link.best_sample()
                    .map_or(UNMEASURED_LINK_MS, |(rtt, _)| rtt)
            })
            .max()
    }

    fn agreement_mismatch(&self, agreement: &[u8; 32]) -> bool {
        // Before its first player sends Ready a relay advertises zeroes,
        // which are not a proposal. A nonempty mask authenticates its choice.
        self.links
            .iter()
            .any(|link| link.ready != 0 && link.agreement != *agreement)
    }

    /// Relays forwarding a player DATA packet from `source` to `target`.
    pub(crate) fn data_links(&self, source: u8, target: u8) -> Vec<usize> {
        (0..self.links.len())
            .filter(|&position| {
                if self.links[position].lost {
                    return false;
                }
                let sources = self.links[position].sources & !(1 << source);
                if target == BROADCAST {
                    sources != 0
                } else {
                    target < MAX_PEERS && sources & (1 << target) != 0
                }
            })
            .collect()
    }

    pub(crate) fn link_data(
        &mut self,
        position: usize,
        source: u8,
        target: u8,
        payload: &[u8],
    ) -> Result<ForwardDatagram, RelayError> {
        let mut body = Vec::with_capacity(2 + payload.len());
        body.extend([source, target]);
        body.extend_from_slice(payload);
        self.packet(position, DATA_KIND, &body)
    }

    pub(crate) const fn data_len(payload: usize) -> usize {
        LINK_HEADER + 2 + payload + MAC_LEN
    }

    fn packet(
        &mut self,
        position: usize,
        kind: u8,
        payload: &[u8],
    ) -> Result<ForwardDatagram, RelayError> {
        let magic = self.link_magic();
        let link = &mut self.links[position];
        link.sent = link
            .sent
            .checked_add(1)
            .ok_or(RelayError::CounterExhausted)?;
        let mut bytes = Vec::with_capacity(LINK_HEADER + payload.len() + MAC_LEN);
        bytes.extend_from_slice(magic);
        bytes.extend_from_slice(&self.room);
        bytes.push(self.own);
        bytes.extend_from_slice(&link.sent.to_le_bytes());
        bytes.push(kind);
        bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes.extend_from_slice(payload);
        let tag = self.link.mac(LINK_DOMAIN, &bytes).finalize().into_bytes();
        bytes.extend_from_slice(&tag);
        Ok(ForwardDatagram {
            endpoint: link.endpoint,
            bytes,
        })
    }

    /// Authenticate a link packet. Its MAC and sequence prove the sender, so
    /// a relay whose datagrams leave from another address (NAT, a reserved
    /// IP) still links; replies always go to the roster address.
    fn open<'a>(&mut self, bytes: &'a [u8]) -> Result<(usize, u8, &'a [u8]), RelayError> {
        if bytes.len() < LINK_HEADER + MAC_LEN
            || usize::from(u16::from_le_bytes([bytes[30], bytes[31]]))
                != bytes.len() - LINK_HEADER - MAC_LEN
        {
            return Err(RelayError::Malformed);
        }
        let position = self
            .links
            .iter()
            .position(|link| link.index == bytes[20])
            .ok_or(RelayError::Authentication)?;
        // A lost relay's players departed here; nothing it sends counts.
        if self.links[position].lost {
            return Err(RelayError::Unregistered);
        }
        self.link
            .mac(LINK_DOMAIN, &bytes[..bytes.len() - MAC_LEN])
            .verify_slice(&bytes[bytes.len() - MAC_LEN..])
            .map_err(|_| RelayError::Authentication)?;
        self.links[position].received.accept(read_u64(bytes, 21)?)?;
        Ok((
            position,
            bytes[29],
            &bytes[LINK_HEADER..bytes.len() - MAC_LEN],
        ))
    }

    /// Startup: the coordinator starts once every relay reports the full
    /// roster ready, leaving its slowest link time to hear. The others place
    /// the same start on their own clocks and keep slewing toward it. Ordinary
    /// cancellation goes through the coordinator, on any relay's request;
    /// an agreement mismatch between relays refuses the start on each relay
    /// itself, as does another link version (`federation_receive`). One
    /// between two players of one relay refuses it there, and that cancelled
    /// startup asks the coordinator to cancel everywhere.
    /// Each relay requests cancellation once its loading limit is reached.
    pub(super) fn coordinate(&mut self, ordering: &mut OrderingRoom, now_ms: u64) {
        // VERA's initial-world agreement has no native counterpart. Reject
        // proved disagreement instead of treating the other relay as unready
        // until the loading timeout. Keep checking cancelled starts: a late
        // proof can replace a generic cancellation reason on this relay.
        if ordering.starts_at.is_none()
            && self.agreement_mismatch(&ordering.agreement)
            && !ordering.agreement_mismatch
        {
            ordering.refuse_start(now_ms);
        }
        if ordering.finished_at.is_some() {
            return;
        }
        // Each relay ends only its own players' places, and one that restarts
        // can neither resume its link nor recreate the room. Once a started
        // two-relay room has not heard the other relay for as long as a player
        // may be silent, its players depart as lost after the last frame it
        // sealed here, and the merge goes on without it. With more relays the
        // survivors would have to agree on that frame, which the link format
        // cannot carry, so such a room ends only once its own players have
        // left and every other relay has been silent that long.
        if ordering.starts_at.is_some() && self.links.len() > 1 && !self.adjudicated {
            if ordering.active & self.local == 0
                && self.links.iter().all(|link| {
                    link.echo
                        .is_none_or(|(_, heard)| now_ms.saturating_sub(heard) >= super::ABSENT_MS)
                })
            {
                ordering.abandon(now_ms);
                return;
            }
        } else if ordering.starts_at.is_some() && self.links.len() == 1 {
            for link in &mut self.links {
                let heard = link.echo.map_or(ordering.created_ms, |(_, heard)| heard);
                if link.lost || now_ms.saturating_sub(heard) < super::ABSENT_MS {
                    continue;
                }
                link.lost = true;
                for source in 0..MAX_PEERS {
                    if ordering.active & link.sources & (1 << source) != 0 {
                        ordering.accept_remote(link.sealed + 1, source, 0, &[1]);
                    }
                }
            }
        }
        let overdue = ordering.starts_at.is_none()
            && now_ms.saturating_sub(ordering.created_ms) >= super::LOADING_LIMIT_MS;
        if overdue {
            // A relay whose players never sent Ready has no room to ask with,
            // so every relay asks once its own startup reaches the limit.
            ordering.cancel_requested = true;
        }
        if ordering.starts_at.is_none()
            && if self.own == 0 {
                ordering.cancel_requested || self.links.iter().any(|link| link.cancelled)
            } else {
                // A coordinator that never got a room, or already dropped it,
                // cannot answer; its silence past the limit cancels here.
                self.links.iter().any(|link| {
                    link.index == 0
                        && (link.cancelled
                            || overdue
                                && link.echo.is_none_or(|(_, heard)| {
                                    now_ms.saturating_sub(heard) >= COORDINATOR_SILENCE_MS
                                }))
                })
            }
        {
            ordering.cancel(now_ms);
            return;
        }
        if self.own == 0 {
            if ordering.starts_at.is_none()
                && self.ready(ordering.ready, &ordering.agreement)
                    == ordering.certificate.sources_mask
            {
                let slowest = self.slowest_round_trip().unwrap_or(0);
                ordering.starts_at = Some(now_ms + START_DELAY_MS + slowest);
            }
            return;
        }
        // A relay left alone keeps its own start.
        let Some(target) = self
            .links
            .iter()
            .find(|link| link.index == 0 && !link.lost)
            .and_then(Link::local_start)
        else {
            return;
        };
        // At most a millisecond per elapsed millisecond, however often this
        // relay passes: its frame clock runs at most double speed, or stands,
        // while it converges.
        let step = now_ms.saturating_sub(self.slewed_ms);
        self.slewed_ms = now_ms;
        // While the match stands so does its start: the resume moves it, and
        // a FRAME header can tell the new one before that entry is here.
        if ordering.controls.stop().is_some() {
            return;
        }
        ordering.starts_at = Some(match ordering.starts_at {
            None => target,
            Some(start) if start < target => target.min(start + step),
            Some(start) => target.max(start.saturating_sub(step)),
        });
    }

    /// Link packets due this pass: at each new seal, and otherwise paced.
    /// Each entry goes once, and again only once its acknowledgement is
    /// overdue; a relay that misses one ignores what follows until then.
    pub(super) fn frames(&mut self, view: &LinkView, now_ms: u64) -> Vec<ForwardDatagram> {
        let mut output = Vec::new();
        let flush = std::mem::take(&mut self.flush);
        let outbox_end = self.outbox_base + self.outbox.len() as u64;
        let held = self
            .links
            .iter()
            .filter(|link| !link.lost)
            .map(|link| link.acked)
            .min()
            .unwrap_or(outbox_end);
        while self.outbox_base < held && self.outbox.pop_front().is_some() {
            self.outbox_base += 1;
        }
        for position in 0..self.links.len() {
            let link = &mut self.links[position];
            if link.lost {
                continue;
            }
            while link
                .flights
                .front()
                .is_some_and(|&(end, _)| end <= link.acked)
            {
                link.flights.pop_front();
            }
            let overdue = link
                .best_sample()
                .map_or(UNMEASURED_LINK_MS, |(rtt, _)| rtt)
                + RESEND_MARGIN_MS;
            let resend = link
                .flights
                .front()
                .is_some_and(|&(_, at)| now_ms.saturating_sub(at) >= overdue);
            if !resend
                && !flush
                && link.last_sent.is_some_and(|(at, sealed)| {
                    sealed == view.sealed && now_ms.saturating_sub(at) < LINK_INTERVAL_MS
                })
            {
                continue;
            }
            let start_at = if self.own == 0 {
                view.starts_at.unwrap_or(0)
            } else {
                0
            };
            let (echo_ms, echo_hold) = link.echo.map_or((0, 0), |(sent, received)| {
                (
                    sent,
                    now_ms.saturating_sub(received).min(u64::from(u32::MAX)) as u32,
                )
            });
            let acknowledged = link.inbox_next;
            let mut first = if resend {
                link.acked
            } else {
                link.acked.max(link.sent_next)
            }
            .max(self.outbox_base);
            let sent_from = first;
            for _ in 0..LINK_PACKETS {
                let mut entries = Vec::new();
                let mut count = 0u8;
                let mut next = first;
                while next < outbox_end && count < u8::MAX {
                    let entry = &self.outbox[(next - self.outbox_base) as usize].1;
                    if LINK_HEADER + FRAME_HEADER + entries.len() + entry.len() + MAC_LEN
                        > MAX_DATAGRAM
                    {
                        break;
                    }
                    entries.extend_from_slice(entry);
                    count += 1;
                    next += 1;
                }
                // Our seal covers this packet only up to the first entry it
                // leaves out; outbox entries are in frame order.
                let sealed = if next == outbox_end {
                    view.sealed
                } else {
                    self.outbox[(next - self.outbox_base) as usize].0 - 1
                };
                let mut payload = Vec::with_capacity(FRAME_HEADER + entries.len());
                payload.extend_from_slice(&(view.ready & self.local).to_le_bytes());
                let mut flags = if view.cancelled { CANCEL_START } else { 0 };
                if self.adjudicated {
                    flags |= view.adjudicated_flags;
                }
                payload.push(flags);
                payload.extend_from_slice(&start_at.to_le_bytes());
                payload.extend_from_slice(&now_ms.to_le_bytes());
                payload.extend_from_slice(&echo_ms.to_le_bytes());
                payload.extend_from_slice(&echo_hold.to_le_bytes());
                payload.extend_from_slice(&acknowledged.to_le_bytes());
                payload.extend_from_slice(&first.to_le_bytes());
                payload.extend_from_slice(&sealed.to_le_bytes());
                payload.extend_from_slice(&view.agreement);
                payload.push(count);
                payload.extend_from_slice(&entries);
                for _ in 0..if count == 0 { 1 } else { LINK_COPIES } {
                    if let Ok(datagram) = self.packet(position, FRAME_KIND, &payload) {
                        output.push(datagram);
                    }
                }
                first = next;
                if next == outbox_end {
                    break;
                }
            }
            let link = &mut self.links[position];
            if resend {
                link.flights.clear();
            }
            if first > sent_from {
                link.flights.push_back((first, now_ms));
            }
            link.sent_next = first;
            link.last_sent = Some((now_ms, view.sealed));
        }
        if self.own != 0
            && !view.paces.is_empty()
            && self
                .paces_sent_ms
                .is_none_or(|at| now_ms.saturating_sub(at) >= PACE_FORWARD_MS)
            && let Some(position) = self
                .links
                .iter()
                .position(|link| link.index == 0 && !link.lost)
        {
            let mut payload = vec![(view.paces.len() / PACE_FORWARD_ENTRY) as u8];
            payload.extend_from_slice(&view.paces);
            if let Ok(datagram) = self.packet(position, PACE_KIND, &payload) {
                output.push(datagram);
                self.paces_sent_ms = Some(now_ms);
            }
        }
        // Each client report repeats the sample before, so a lost link
        // datagram loses none; they go at the pass they arrive in.
        if self.own != 0
            && !view.checksums.is_empty()
            && let Some(position) = self
                .links
                .iter()
                .position(|link| link.index == 0 && !link.lost)
        {
            let mut payload = vec![view.checksums.len() as u8];
            for &(source, frame, checksum) in &view.checksums {
                payload.push(source);
                payload.extend_from_slice(&frame.to_le_bytes());
                payload.extend_from_slice(&checksum.to_le_bytes());
            }
            if let Ok(datagram) = self.packet(position, CHECKSUM_KIND, &payload) {
                output.push(datagram);
            }
        }
        if !view.silence.is_empty() {
            let mut payload = vec![(view.silence.len() / SILENCE_ENTRY) as u8];
            payload.extend_from_slice(&view.silence);
            for position in 0..self.links.len() {
                if self.links[position].lost {
                    continue;
                }
                for (kind, payload) in [
                    (SILENCE_KIND, &payload[..]),
                    (BEHIND_KIND, &view.behind.to_le_bytes()[..]),
                ] {
                    if let Ok(datagram) = self.packet(position, kind, payload) {
                        output.push(datagram);
                    }
                }
            }
            self.silence_sent_ms = Some(now_ms);
        }
        output
    }

    /// Whether this pass reports when this relay last heard its players.
    fn silence_due(&self, now_ms: u64) -> bool {
        self.silence_sent_ms
            .is_none_or(|at| now_ms.saturating_sub(at) >= SILENCE_FORWARD_MS)
    }

    /// Another relay's report of when it last heard its players. A late copy
    /// never makes a player's silence longer.
    fn receive_silence(
        &mut self,
        position: usize,
        payload: &[u8],
        ordering: &mut OrderingRoom,
        now_ms: u64,
    ) -> Result<(), RelayError> {
        let count = usize::from(*payload.first().ok_or(RelayError::Malformed)?);
        let link = &mut self.links[position];
        if payload.len() != 1 + count * SILENCE_ENTRY
            || payload[1..]
                .chunks_exact(SILENCE_ENTRY)
                .any(|entry| entry[0] >= MAX_PEERS || link.sources & (1 << entry[0]) == 0)
        {
            return Err(RelayError::Malformed);
        }
        for entry in payload[1..].chunks_exact(SILENCE_ENTRY) {
            let source = &mut ordering.sources[usize::from(entry[0])];
            let heard = now_ms.saturating_sub(u64::from(read_u32(entry, 1)?));
            source.heard_ms = source.heard_ms.max(heard);
        }
        link.reports_silence = true;
        Ok(())
    }

    /// Another relay's players it names as unable to keep up, of those it
    /// homes.
    fn receive_behind(&mut self, position: usize, payload: &[u8]) -> Result<(), RelayError> {
        let link = self.links.get_mut(position).ok_or(RelayError::Malformed)?;
        let behind = read_u32(payload, 0)?;
        if payload.len() != std::mem::size_of::<u32>() || behind & !link.sources != 0 {
            return Err(RelayError::Malformed);
        }
        link.behind = behind;
        Ok(())
    }

    /// The coordinator compares a follower's forwarded checksum reports
    /// with its own.
    fn receive_checksums(
        &self,
        position: usize,
        payload: &[u8],
        ordering: &mut OrderingRoom,
        now_ms: u64,
    ) -> Result<(), RelayError> {
        let count = usize::from(*payload.first().ok_or(RelayError::Malformed)?);
        if self.own != 0 || payload.len() != 1 + count * CHECKSUM_FORWARD_ENTRY {
            return Err(RelayError::Malformed);
        }
        let sources = self.links[position].sources;
        if payload[1..]
            .chunks_exact(CHECKSUM_FORWARD_ENTRY)
            .any(|entry| entry[0] >= MAX_PEERS || sources & (1 << entry[0]) == 0)
        {
            return Err(RelayError::Malformed);
        }
        for entry in payload[1..].chunks_exact(CHECKSUM_FORWARD_ENTRY) {
            ordering.record_checksum(
                entry[0],
                read_u32(entry, 1)?,
                read_u32(entry, 5)?,
                true,
                now_ms,
            );
        }
        Ok(())
    }

    /// The coordinator stores a follower's forwarded reports as its own.
    fn receive_paces(
        &self,
        position: usize,
        sequence: u64,
        payload: &[u8],
        ordering: &mut OrderingRoom,
        now_ms: u64,
    ) -> Result<(), RelayError> {
        let count = usize::from(*payload.first().ok_or(RelayError::Malformed)?);
        if self.own != 0 || payload.len() != 1 + count * PACE_FORWARD_ENTRY {
            return Err(RelayError::Malformed);
        }
        let sources = self.links[position].sources;
        for entry in payload[1..].chunks_exact(PACE_FORWARD_ENTRY) {
            let source = entry[0];
            let pace = OrderPace::parse(entry[1])?;
            if source >= MAX_PEERS || sources & (1 << source) == 0 {
                return Err(RelayError::Malformed);
            }
            let sample = crate::link::PaceSegment {
                pace,
                frames_per_second: u16::from_le_bytes([entry[2], entry[3]]),
                tick_micros: read_u32(entry, 4)?,
            };
            let age = read_u32(entry, 8)?;
            let state = &mut ordering.sources[usize::from(source)];
            let (last_packet, last_age) = state.forwarded_pace;
            if sequence <= last_packet {
                continue;
            }
            state.forwarded_pace = (sequence, age);
            // Copies age by at least one forwarding interval at the sender.
            // Arrival jitter must not turn them into fresh Behind samples.
            if u64::from(age.saturating_sub(last_age)) >= PACE_FORWARD_MS
                && state.pace.is_some_and(|p| {
                    p.pace == sample.pace
                        && p.frames_per_second == sample.frames_per_second
                        && p.tick_micros.unwrap_or(0) == sample.tick_micros
                })
            {
                continue;
            }
            ordering.report_pace(source, sample, now_ms.saturating_sub(u64::from(age)));
        }
        Ok(())
    }

    /// Apply one authenticated FRAME. Remote entries enter the ordering room
    /// only contiguously, so each is merged exactly once.
    fn receive_frame(
        &mut self,
        position: usize,
        payload: &[u8],
        ordering: Option<&mut OrderingRoom>,
        now_ms: u64,
    ) -> Result<(), RelayError> {
        if payload.len() < FRAME_HEADER
            || payload[4]
                > (if self.adjudicated {
                    CANCEL_START | MATCH_FAILED | MATCH_STARTED
                } else {
                    CANCEL_START
                })
        {
            return Err(RelayError::Malformed);
        }
        let ack = read_u64(payload, 33)?;
        let first = read_u64(payload, 41)?;
        let sealed = read_u32(payload, 49)?;
        let sources = self.links[position].sources;
        let from_coordinator = self.links[position].index == 0;
        let mut entries = Vec::with_capacity(usize::from(payload[85]));
        let mut offset = FRAME_HEADER;
        for _ in 0..payload[85] {
            if payload.len() < offset + ENTRY_HEADER {
                return Err(RelayError::Malformed);
            }
            let frame = read_u32(payload, offset)?;
            let source = payload[offset + 4];
            let batch_id = read_u64(payload, offset + 5)?;
            let length = usize::from(u16::from_le_bytes([
                payload[offset + 13],
                payload[offset + 14],
            ]));
            let end = offset + ENTRY_HEADER + length;
            // The coordinator's control entries: a rate change, LE rate u16
            // and the slow source, or a desync, speed or pause record's tail.
            let control = source == CONTROL_SOURCE && from_coordinator;
            if payload.len() < end
                || frame == 0
                || if control {
                    match batch_id {
                        RATE_BATCH => length != RATE_TAIL,
                        DESYNC_BATCH => length != DESYNC_TAIL,
                        SPEED_BATCH => length != SPEED_TAIL,
                        PAUSE_BATCH | RESUME_BATCH => length != PAUSE_TAIL,
                        // A new control batch bumps the link version
                        // (LINK_MAGIC and MARKED_LINK_MAGIC), unless it goes
                        // only to relays that said they read it.
                        _ => true,
                    }
                } else if source >= MAX_PEERS || sources & (1 << source) == 0 {
                    true
                } else if batch_id == 0 {
                    // A departure carries nothing, or 1 when silence ended it.
                    length > 1 || (length == 1 && payload[offset + ENTRY_HEADER] != 1)
                } else {
                    length == 0 || length > ORDERING_BATCH_CAPACITY
                }
            {
                return Err(RelayError::Malformed);
            }
            entries.push((frame, source, batch_id, offset + ENTRY_HEADER..end));
            offset = end;
        }
        if offset != payload.len() || ack > self.outbox_base + self.outbox.len() as u64 {
            return Err(RelayError::Malformed);
        }
        let link = &mut self.links[position];
        if link.controls.is_none() {
            link.frames_unreported = link.frames_unreported.saturating_add(1);
        }
        link.ready = read_u32(payload, 0)? & sources;
        let flags = payload[4];
        link.cancelled |= flags & CANCEL_START != 0;
        if flags & MATCH_STARTED != 0 {
            link.heard_started = Some(now_ms);
            self.peer_failed |= flags & MATCH_FAILED != 0;
        }
        link.agreement = field(payload, 53)?;
        if link.index == 0 {
            // A resume moves it on. A packet sent before that and overtaken
            // must not move it back.
            link.start_at = link.start_at.max(read_u64(payload, 5)?);
        }
        let sent_ms = read_u64(payload, 13)?;
        let echo_ms = read_u64(payload, 21)?;
        if echo_ms != 0 && echo_ms <= now_ms {
            link.echoed_ms = link.echoed_ms.max(echo_ms);
            let hold = u64::from(read_u32(payload, 29)?);
            let rtt = (now_ms - echo_ms).saturating_sub(hold);
            // Their clock minus ours, from the midpoints of both legs.
            let offset = (2 * i128::from(sent_ms)
                - i128::from(hold)
                - i128::from(echo_ms)
                - i128::from(now_ms))
                / 2;
            let sample = (
                rtt,
                offset.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
            );
            if link.samples.len() < CLOCK_SAMPLES {
                link.samples.push(sample);
            } else {
                link.samples[link.next_sample] = sample;
            }
            link.next_sample = (link.next_sample + 1) % CLOCK_SAMPLES;
        }
        if link.echo.is_none_or(|(sent, _)| sent_ms > sent) {
            link.echo = Some((sent_ms, now_ms));
        }
        link.acked = link.acked.max(ack);
        let start = link.local_start();
        let Some(ordering) = ordering else {
            return Ok(());
        };
        if first > link.inbox_next {
            return Ok(());
        }
        let fresh = (link.inbox_next - first) as usize;
        if entries
            .iter()
            .skip(fresh)
            .any(|(frame, ..)| *frame <= ordering.head)
        {
            return Err(RelayError::Malformed);
        }
        // A finished room already has every entry it will archive.
        if ordering.finished_at.is_none() {
            for (frame, source, batch_id, range) in entries.iter().skip(fresh).cloned() {
                let opaque = &payload[range];
                if source == CONTROL_SOURCE
                    && matches!(batch_id, SPEED_BATCH | PAUSE_BATCH | RESUME_BATCH)
                {
                    ordering.accept_control(self, frame, batch_id, opaque, start);
                } else {
                    ordering.accept_remote(frame, source, batch_id, opaque);
                }
            }
        }
        if let Some(link) = self.links.get_mut(position) {
            link.inbox_next = link.inbox_next.max(first + entries.len() as u64);
            link.sealed = link.sealed.max(sealed);
        }
        Ok(())
    }
}

impl RelayServer {
    /// A packet from another relay of a federated match.
    pub(crate) fn federation_receive(
        &mut self,
        bytes: &[u8],
        now: u64,
        now_ms: u64,
    ) -> Result<Vec<ForwardDatagram>, RelayError> {
        if bytes.len() < LINK_HEADER + MAC_LEN {
            return Err(RelayError::Malformed);
        }
        let id: [u8; 16] = field(bytes, 4)?;
        let room = self.rooms.get_mut(&id).ok_or(RelayError::Unregistered)?;
        let federation = room.federation.as_mut().ok_or(RelayError::Unregistered)?;
        let (position, kind, payload) = federation.open(bytes)?;
        if !self
            .ingress
            .admit_part(&mut room.ingress, now, 1, INGRESS_PER_SECOND)
        {
            return Err(RelayError::RateLimited);
        }
        self.ingress.charge_part(&mut room.ingress, 1);
        // Relays of two link versions cannot merge one stream, so each that
        // reads the other's version refuses the startup itself. No relay can
        // have started it: the coordinator never read the other's readiness.
        if bytes[2] != federation.link_magic()[2] {
            match room.ordering.as_mut() {
                Some(ordering) => {
                    if ordering.starts_at.is_none() && ordering.finished_at.is_none() {
                        ordering.cancel(now_ms);
                    }
                }
                None => self.closed_startups.close(id, now),
            }
            return Err(RelayError::Malformed);
        }
        match kind {
            FRAME_KIND => {
                federation.receive_frame(position, payload, room.ordering.as_mut(), now_ms)?;
                // Only the coordinator's cancel binds; it honours any request.
                if payload[4] & CANCEL_START != 0
                    && room.ordering.is_none()
                    && (federation.own == 0 || federation.links[position].index == 0)
                {
                    self.closed_startups.close(id, now);
                }
                self.advance_ordering_room(id, now_ms);
                Ok(Vec::new())
            }
            DATA_KIND => {
                // `[source][target][data]`.
                let &[source, target, ref data @ ..] = payload else {
                    return Err(RelayError::Malformed);
                };
                if source >= MAX_PEERS
                    || federation.links[position].sources & (1 << source) == 0
                    || !data_fits(target, data)
                {
                    return Err(RelayError::Malformed);
                }
                let receives = |peer: &Peer| data_recipient(peer, source, target, now_ms);
                let cost = (room.peers.iter().filter(|peer| receives(peer)).count()
                    * (envelope::OVERHEAD + 1 + data.len())) as u64;
                if !room.outgoing.permits(now, cost, ROOM_BYTES_PER_SECOND)
                    || !self.outgoing.admit_part(
                        &mut room.outgoing,
                        now,
                        cost,
                        TOTAL_BYTES_PER_SECOND,
                    )
                {
                    return Err(RelayError::RateLimited);
                }
                self.outgoing.charge_part(&mut room.outgoing, cost);
                room.peers
                    .iter_mut()
                    .filter(|peer| receives(peer))
                    .map(|peer| {
                        server_packet(peer, DATA, source, data, now_ms, crate::link::SEND_OTHER)
                    })
                    .collect()
            }
            PACE_KIND => {
                if let Some(ordering) = room.ordering.as_mut() {
                    federation.receive_paces(
                        position,
                        read_u64(bytes, 21)?,
                        payload,
                        ordering,
                        now_ms,
                    )?;
                }
                Ok(Vec::new())
            }
            CHECKSUM_KIND => {
                if let Some(ordering) = room.ordering.as_mut() {
                    federation.receive_checksums(position, payload, ordering, now_ms)?;
                }
                Ok(Vec::new())
            }
            SILENCE_KIND => {
                if let Some(ordering) = room.ordering.as_mut() {
                    federation.receive_silence(position, payload, ordering, now_ms)?;
                }
                Ok(Vec::new())
            }
            BEHIND_KIND => {
                federation.receive_behind(position, payload)?;
                Ok(Vec::new())
            }
            CONTROLS_KIND => {
                federation.receive_controls(position, payload, room.ordering.as_mut(), now_ms)?;
                Ok(Vec::new())
            }
            _ => Err(RelayError::Malformed),
        }
    }

    /// Start agreement and contribution exchange for every federated room.
    pub fn drain_federation(&mut self, now_ms: u64, now: u64) -> Vec<ForwardDatagram> {
        self.prune(now, now_ms);
        let mut output = Vec::new();
        for (id, room) in &mut self.rooms {
            let Some(federation) = room.federation.as_mut() else {
                continue;
            };
            if let Some(ordering) = room.ordering.as_mut() {
                federation.coordinate(ordering, now_ms);
                federation.settle(ordering, &self.key, now_ms, now);
            }
            let view = match room.ordering.as_mut() {
                Some(ordering) => LinkView {
                    adjudicated_flags: ordering.adjudicated_link_flags(now_ms),
                    ready: ordering.ready,
                    agreement: ordering.agreement,
                    cancelled: ordering.cancel_requested
                        || (ordering.starts_at.is_none() && ordering.finished_at.is_some()),
                    starts_at: ordering.starts_at,
                    sealed: ordering.sealed,
                    paces: if federation.own == 0 {
                        Vec::new()
                    } else {
                        ordering.local_paces(federation.local(), now_ms)
                    },
                    checksums: std::mem::take(&mut ordering.forward_checksums),
                    silence: if federation.silence_due(now_ms) {
                        ordering.local_silence(now_ms)
                    } else {
                        Vec::new()
                    },
                    behind: ordering.local_behind(),
                },
                None => LinkView {
                    adjudicated_flags: 0,
                    ready: 0,
                    agreement: [0; 32],
                    cancelled: self.closed_startups.contains(id),
                    starts_at: None,
                    sealed: 0,
                    paces: Vec::new(),
                    checksums: Vec::new(),
                    silence: Vec::new(),
                    behind: 0,
                },
            };
            let mut datagrams = federation.frames(&view, now_ms);
            datagrams.extend(federation.control_packets(room.ordering.as_ref(), now_ms));
            let cost = datagrams
                .iter()
                .map(|datagram| datagram.bytes.len() as u64)
                .sum();
            if self
                .outgoing
                .admit_part(&mut room.outgoing, now, cost, TOTAL_BYTES_PER_SECOND)
            {
                self.outgoing.charge_part(&mut room.outgoing, cost);
                output.extend(datagrams);
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        TestDirectory, certificate, client, connect, endpoint, events, probe_status, pull, renew,
        told_silent, unix,
    };
    use super::*;

    const LINK_MS: u64 = 88;
    // `Match::stream`'s source for a DESYNC record.
    const DESYNC_MARK: u8 = u8::MAX - 1;
    // Relay B's process clock runs this far ahead of A's.
    const CLOCK_B: u64 = 1000;

    /// San Francisco and Singapore: source 0 homed on A, source 1 on B.
    struct Match {
        relays: [RelayServer; 2],
        journals: [TestDirectory; 2],
        clients: [ClientSession; 2],
        addresses: [SocketAddrV4; 2],
        links: Vec<(u64, usize, Vec<u8>)>,
        link_delay_ms: [u64; 2],
        delivered: Vec<ForwardDatagram>,
        drop_first_copies: bool,
        // When each relay sent a link datagram carrying entries, and how
        // many of relay A's are still to be lost.
        carried: [Vec<u64>; 2],
        lose: usize,
        // Relay B's silence reports are lost, as from an older relay.
        untold: bool,
        now: u64,
    }

    impl Match {
        fn new(drop_first_copies: bool) -> Self {
            Self::build(drop_first_copies, [true; 2])
        }

        /// A match whose players on unready relays connect but never send Ready.
        fn build(drop_first_copies: bool, ready: [bool; 2]) -> Self {
            Self::with_agreements(drop_first_copies, ready, [[7; 32]; 2])
        }

        fn with_agreements(
            drop_first_copies: bool,
            ready: [bool; 2],
            agreements: [[u8; 32]; 2],
        ) -> Self {
            let keys = [SecretKey::new([11; 32]), SecretKey::new([12; 32])];
            let addresses = [
                SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 5000),
                SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 2), 5000),
            ];
            let roster = sign_federation_roster(
                [5; 16],
                &[(addresses[0], 1, &keys[0]), (addresses[1], 2, &keys[1])],
                &SecretKey::new([9; 32]),
            )
            .unwrap();
            // Deployed relays journal every merged frame.
            let journals = [TestDirectory::new(), TestDirectory::new()];
            let mut game = Self {
                relays: [
                    RelayServer::with_journal(keys[0].clone(), 2, &journals[0].0).unwrap(),
                    RelayServer::with_journal(keys[1].clone(), 2, &journals[1].0).unwrap(),
                ],
                journals,
                clients: [client(&keys[0], 0), client(&keys[1], 1)],
                addresses,
                links: Vec::new(),
                link_delay_ms: [LINK_MS; 2],
                delivered: Vec::new(),
                drop_first_copies,
                carried: [Vec::new(), Vec::new()],
                lose: 0,
                untold: false,
                now: 0,
            };
            for relay in 0..2 {
                let clock = game.clock(relay);
                game.clients[relay].set_federation(&roster).unwrap();
                connect(&mut game.relays[relay], &mut game.clients[relay], clock);
                if ready[relay] {
                    let mut bytes = Vec::new();
                    game.clients[relay]
                        .configure_ordering(
                            &certificate(&keys[relay], 3, 2000),
                            agreements[relay],
                            &mut bytes,
                        )
                        .unwrap();
                    events(
                        &mut game.relays[relay],
                        &mut game.clients[relay],
                        &bytes,
                        clock,
                    );
                }
            }
            game
        }

        fn clock(&self, relay: usize) -> u64 {
            self.now + relay as u64 * CLOCK_B
        }

        fn ordering(&self, relay: usize) -> &OrderingRoom {
            self.relays[relay].rooms[&[5; 16]]
                .ordering
                .as_ref()
                .unwrap()
        }

        fn route(&mut self, from: usize, datagrams: Vec<ForwardDatagram>) {
            // Copies differ only in their sequence number and MAC.
            let body = |bytes: &[u8]| bytes[29..bytes.len() - MAC_LEN].to_vec();
            let mut datagrams = datagrams.into_iter().peekable();
            while let Some(datagram) = datagrams.next() {
                if datagram.endpoint == self.addresses[1 - from] {
                    let copied = datagrams
                        .peek()
                        .is_some_and(|next| body(&next.bytes) == body(&datagram.bytes));
                    let carries = datagram.bytes[29] == FRAME_KIND
                        && datagram.bytes[LINK_HEADER + FRAME_HEADER - 1] != 0;
                    if carries {
                        self.carried[from].push(self.now);
                    }
                    let lost = carries && from == 0 && self.lose > 0;
                    self.lose -= usize::from(lost);
                    let untold = from == 1 && self.untold && datagram.bytes[29] == SILENCE_KIND;
                    if !(self.drop_first_copies && copied || lost || untold) {
                        self.links.push((
                            self.now + self.link_delay_ms[from],
                            1 - from,
                            datagram.bytes,
                        ));
                    }
                } else {
                    self.delivered.push(datagram);
                }
            }
        }

        fn step(&mut self) {
            self.now += 1;
            for relay in 0..2 {
                let clock = self.clock(relay);
                self.relays[relay].advance_clock(clock, unix(clock));
                let datagrams = self.relays[relay].drain_federation(clock, unix(clock));
                self.route(relay, datagrams);
            }
            let (due, later) = std::mem::take(&mut self.links)
                .into_iter()
                .partition(|(at, ..)| *at <= self.now);
            self.links = later;
            for (_, relay, bytes) in due {
                let clock = self.clock(relay);
                let output = self.relays[relay]
                    .process_at(self.addresses[1 - relay], &bytes, unix(clock), clock)
                    .unwrap();
                self.route(relay, output);
            }
        }

        fn submit(&mut self, relay: usize) -> u32 {
            let clock = self.clock(relay);
            let mut bytes = Vec::new();
            self.clients[relay]
                .test_submit(1, b"move", &mut bytes)
                .unwrap();
            let OrderEvent::Ack { frame, .. } = events(
                &mut self.relays[relay],
                &mut self.clients[relay],
                &bytes,
                clock,
            )[0] else {
                panic!("ack");
            };
            frame
        }

        fn leave(&mut self, relay: usize) {
            let clock = self.clock(relay);
            let mut bytes = Vec::new();
            self.clients[relay].leave_ordering(&mut bytes).unwrap();
            self.relays[relay]
                .process_at(endpoint(&self.clients[relay]), &bytes, unix(clock), clock)
                .unwrap();
        }

        /// The merged stream a relay's player reads, without sequence gaps. A
        /// rate marker reads `(CONTROL_SOURCE, rate << 8 | slow source)`, a
        /// desync `(DESYNC_MARK, sample frame << 40 | outlier << 32 | its
        /// checksum)`.
        fn stream(&mut self, relay: usize) -> Vec<(u64, u32, Option<(u8, u64)>)> {
            let clock = self.clock(relay);
            // A hop that left takes only LEAVE (compaction spec §6.2); its
            // player reads on a renewed one.
            if self.clients[relay].leave.is_some() {
                renew(&mut self.relays[relay], &mut self.clients[relay], clock);
            }
            let mut entries: Vec<(u64, u32, Option<(u8, u64)>)> = Vec::new();
            loop {
                let cursor = entries.last().map_or(1, |(sequence, ..)| sequence + 1);
                let page: Vec<_> = pull(
                    &mut self.relays[relay],
                    &mut self.clients[relay],
                    cursor,
                    clock,
                )
                .into_iter()
                .filter_map(|event| match event {
                    OrderEvent::Entry(OrderEntry::FrameEnd { sequence, frame }) => {
                        Some((sequence, frame, None))
                    }
                    OrderEvent::Entry(OrderEntry::Batch {
                        sequence,
                        frame,
                        source,
                        batch_id,
                        ..
                    }) => Some((sequence, frame, Some((source, batch_id)))),
                    OrderEvent::Entry(OrderEntry::Departure {
                        sequence,
                        frame,
                        source,
                        ..
                    }) => Some((sequence, frame, Some((source, 0)))),
                    OrderEvent::Entry(OrderEntry::Rate {
                        sequence,
                        frame,
                        frames_per_second,
                        source,
                    }) => Some((
                        sequence,
                        frame,
                        Some((
                            CONTROL_SOURCE,
                            u64::from(frames_per_second) << 8
                                | u64::from(source.unwrap_or(CONTROL_SOURCE)),
                        )),
                    )),
                    OrderEvent::Entry(OrderEntry::Desync {
                        sequence,
                        frame,
                        sample_frame,
                        outlier,
                        outlier_checksum,
                        ..
                    }) => Some((
                        sequence,
                        frame,
                        Some((
                            DESYNC_MARK,
                            u64::from(sample_frame) << 40
                                | u64::from(outlier) << 32
                                | u64::from(outlier_checksum),
                        )),
                    )),
                    _ => None,
                })
                .collect();
                if page.is_empty() {
                    return entries;
                }
                entries.extend(page);
            }
        }

        fn checksums(&mut self, relay: usize, samples: &[(u32, u32)]) {
            let clock = self.clock(relay);
            let mut bytes = Vec::new();
            let client = &mut self.clients[relay];
            client.queue_ordering_checksums(samples, clock).unwrap();
            client.test_uplink(None, clock, &mut bytes).unwrap();
            self.relays[relay]
                .process_at(endpoint(&self.clients[relay]), &bytes, unix(clock), clock)
                .unwrap();
        }

        fn pace(
            &mut self,
            relay: usize,
            pace: OrderPace,
            frames_per_second: u16,
            tick_micros: Option<u32>,
        ) {
            let clock = self.clock(relay);
            let mut bytes = Vec::new();
            let client = &mut self.clients[relay];
            client.queue_ordering_pace(pace, frames_per_second, tick_micros);
            client.test_uplink(None, clock, &mut bytes).unwrap();
            self.relays[relay]
                .process_at(endpoint(&self.clients[relay]), &bytes, unix(clock), clock)
                .unwrap();
        }

        /// Own-command latency per side, from submission to its merged frame.
        fn play(&mut self) -> [u64; 2] {
            while self.ordering(0).sealed < 10 || self.ordering(1).sealed < 10 {
                self.step();
            }
            let submitted = self.now;
            let frames = [self.submit(0), self.submit(1)];
            let mut latency = [None; 2];
            while latency.iter().any(Option::is_none) {
                assert!(self.now < submitted + 1000, "commands never merged");
                self.step();
                for relay in 0..2 {
                    if latency[relay].is_none() && self.ordering(relay).head >= frames[relay] {
                        latency[relay] = Some(self.now - submitted);
                    }
                }
            }
            latency.map(Option::unwrap)
        }
    }

    #[test]
    fn federated_relays_merge_one_stream_one_way_apart_and_forward_player_data() {
        let mut game = Match::new(false);
        let latency = game.play();
        let starts = [
            game.ordering(0).starts_at.unwrap(),
            game.ordering(1).starts_at.unwrap(),
        ];
        assert!(
            starts[1].abs_diff(starts[0] + CLOCK_B) <= 1,
            "both relays seal on one timeline"
        );
        for own in latency {
            // A seal wait of at most one 45 Hz turn of three frames, then one
            // way to the other relay; a single central relay costs a full
            // round trip.
            assert!(
                (LINK_MS..=LINK_MS + 68).contains(&own),
                "own command took {own} ms"
            );
        }
        let clock = game.clock(0);
        let mut bytes = Vec::new();
        game.clients[0].data(1, b"probe", &mut bytes).unwrap();
        let output = game.relays[0]
            .process_at(endpoint(&game.clients[0]), &bytes, unix(clock), clock)
            .unwrap();
        game.route(0, output);
        game.leave(1);
        for _ in 0..200 {
            game.step();
        }
        let probe = game
            .delivered
            .iter()
            .find(|datagram| datagram.endpoint == endpoint(&game.clients[1]))
            .unwrap();
        let ServerEvent::Payload { source: 0, bytes } =
            game.clients[1].receive(&probe.bytes).unwrap()
        else {
            panic!("forwarded player data");
        };
        assert_eq!(bytes, b"probe");
        let streams = [game.stream(0), game.stream(1)];
        assert_eq!(
            streams[0], streams[1],
            "both relays emit the same canonical stream"
        );
        let commands: Vec<_> = streams[0].iter().filter_map(|(.., entry)| *entry).collect();
        assert_eq!(commands, [(0, 1), (1, 1), (1, 0)]);
    }

    #[test]
    fn continuous_pacing_applies_one_intermediate_rate_on_both_relays() {
        let mut game = Match::build(false, [false; 2]);
        for i in 0..2 {
            let key = &game.relays[i].key;
            let cert = OrderingCertificate {
                pacing: CertificatePacing::Continuous,
                ..OrderingCertificate::parse(&certificate(key, 3, 2000)).unwrap()
            }
            .sign(key)
            .unwrap();
            let clock = game.clock(i);
            super::super::tests::configure(&mut game.relays[i], &mut game.clients[i], &cert, clock);
        }
        for _ in 0..2_000 {
            game.step();
        }
        for _ in 0..2 {
            game.pace(1, OrderPace::Behind, 26, Some(35_000));
            for _ in 0..1_000 {
                game.step();
            }
        }
        assert_eq!(game.ordering(0).pace.rate, 34);
        assert_eq!(game.ordering(1).pace.rate, 34);
        assert_eq!(game.ordering(0).pace.anchor, game.ordering(1).pace.anchor);
        let first = game.stream(0);
        assert_eq!(first, game.stream(1));
        assert_eq!(
            first
                .iter()
                .filter_map(|(_, _, entry)| *entry)
                .collect::<Vec<_>>(),
            [(CONTROL_SOURCE, 34 << 8 | 1)]
        );
    }

    /// A follower's player who cannot keep up reaches the coordinator, whose
    /// rate change both relays apply after the same frame, so both emit one
    /// stream and seal at the new rate.
    #[test]
    fn a_followers_lagging_player_slows_both_relays_after_one_frame() {
        use OrderPace::*;
        let mut game = Match::new(false);
        while game.ordering(0).sealed < 10 || game.ordering(1).sealed < 10 {
            game.step();
        }
        game.pace(0, KeepingUp, 45, None);
        game.pace(1, Behind, 40, None);
        for _ in 0..1500 {
            game.step();
            // Both relays seal whole turns from the same anchor.
            for relay in 0..2 {
                let ordering = game.ordering(relay);
                let (anchor, _) = ordering.pace.anchor.unwrap_or((0, 0));
                assert_eq!(
                    (ordering.sealed - anchor) % turn_frames(ordering.pace.rate),
                    0,
                    "relay {relay} sealed {} from {anchor}",
                    ordering.sealed
                );
            }
        }
        assert_eq!(game.ordering(0).pace.anchor, game.ordering(1).pace.anchor);
        assert_eq!(
            [game.ordering(0).pace.rate, game.ordering(1).pace.rate],
            [30, 30]
        );
        let sealed = game.ordering(1).sealed;
        for _ in 0..1000 {
            game.step();
        }
        assert!(
            (29..=31).contains(&(game.ordering(1).sealed - sealed)),
            "the follower seals at the new rate"
        );
        let streams = [game.stream(0), game.stream(1)];
        assert_eq!(streams[0], streams[1], "one canonical stream");
        let markers: Vec<_> = streams[0]
            .iter()
            .filter(|(.., entry)| entry.is_some_and(|(source, _)| source == CONTROL_SOURCE))
            .map(|(_, _, entry)| entry.unwrap().1)
            .collect();
        assert_eq!(markers, [30 << 8 | 1], "slowed to 30 for source 1");

        // A shorter return path improves the follower's clock sample. The
        // history eviction clock must move with its sealing clock.
        let follower = game.ordering(1);
        let frame = follower.head;
        let start = follower.starts_at.unwrap();
        let due = follower.frame_due_ms(frame);
        game.link_delay_ms[0] = LINK_MS / 2;
        for _ in 0..1000 {
            game.step();
        }
        let follower = game.ordering(1);
        let new_start = follower.starts_at.unwrap();
        assert_ne!(start, new_start, "the improved sample slewed the clock");
        assert_eq!(
            due - start,
            follower.frame_due_ms(frame) - new_start,
            "same frame, before and after a clock correction"
        );
    }

    /// Only the coordinator compares checksums: a follower forwards its
    /// player's, and both relays emit the coordinator's one DESYNC record
    /// after the same frame.
    #[test]
    fn both_relays_emit_the_coordinators_desync_after_the_same_frame() {
        let mut game = Match::new(false);
        // A player reports a sampled frame only once its relays sealed the one
        // before it.
        while game.ordering(0).sealed < 14 || game.ordering(1).sealed < 14 {
            game.step();
        }
        game.checksums(0, &[(15, 1)]);
        game.checksums(1, &[(15, 2)]);
        for _ in 0..500 {
            game.step();
        }
        let streams = [game.stream(0), game.stream(1)];
        assert_eq!(streams[0], streams[1], "one canonical stream");
        let desyncs: Vec<_> = streams[0]
            .iter()
            .filter_map(|&(_, _, entry)| entry.filter(|(source, _)| *source == DESYNC_MARK))
            .map(|(_, desync)| desync)
            .collect();
        assert_eq!(
            desyncs,
            [15 << 40 | 1 << 32 | 2],
            "the later reporter, of two"
        );
    }

    #[test]
    fn a_follower_slews_its_start_by_elapsed_time_however_often_it_passes() {
        let mut game = Match::new(false);
        game.play();
        // Relay B's start is 50 ms off the coordinator's. Ten passes in one
        // millisecond move it one millisecond; one pass ten later, ten more.
        let clock = game.clock(1);
        let start = game.ordering(1).starts_at.unwrap() + 50;
        let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
        room.ordering.as_mut().unwrap().starts_at = Some(start);
        for (now_ms, passes, moved) in [(clock + 1, 10, 1), (clock + 11, 1, 11)] {
            for _ in 0..passes {
                game.relays[1].drain_federation(now_ms, unix(now_ms));
            }
            assert_eq!(game.ordering(1).starts_at, Some(start - moved));
        }
    }

    #[test]
    fn players_leaving_on_both_relays_at_once_free_both_archives() {
        let mut game = Match::new(false);
        game.play();
        game.leave(0);
        game.leave(1);
        for _ in 0..400 {
            game.step();
        }
        // Each relay sealed frames past its last merge before the other's
        // departure arrived, and merges their frame ends after finishing.
        for relay in 0..2 {
            let ordering = game.ordering(relay);
            assert!(ordering.finished_at.is_some() && !ordering.storage_failed);
            assert_eq!(ordering.head, ordering.sealed);
            let clock = game.clock(relay) + crate::MAX_TICKET_LIFETIME * 1000;
            game.relays[relay].advance_clock(clock, unix(clock));
            assert!(!game.journals[relay].0.join("05".repeat(16)).exists());
        }
    }

    #[test]
    fn a_relay_ends_the_match_once_its_players_left_and_the_other_relay_went_silent() {
        let mut game = Match::new(false);
        game.play();
        game.leave(0);
        // Relay B restarts and loses the room, so its player's departure never
        // reaches relay A. A ends the match once B has been silent as long as
        // a player may be, and frees the archive after the replay grace.
        let room = &game.relays[0].rooms[&[5; 16]];
        let (_, heard) = room.federation.as_ref().unwrap().links[0].echo.unwrap();
        for (now_ms, finished) in [(heard + ABSENT_MS - 1, false), (heard + ABSENT_MS, true)] {
            game.relays[0].drain_federation(now_ms, unix(now_ms));
            game.relays[0].advance_clock(now_ms, unix(now_ms));
            assert_eq!(game.ordering(0).finished_at.is_some(), finished);
        }
        let freed = heard + ABSENT_MS + crate::MAX_TICKET_LIFETIME * 1000;
        game.relays[0].advance_clock(freed, unix(freed));
        assert!(!game.journals[0].0.join("05".repeat(16)).exists());
    }

    #[test]
    fn silent_players_depart_as_lost_once_from_their_own_relay() {
        let mut game = Match::new(false);
        game.play();
        // Neither player sends anything for ten minutes while the relays keep
        // their link. Each relay ends only the place it homes, and both merge
        // both departures.
        for _ in 0..ABSENT_MS / 1000 {
            game.now += 999;
            game.step();
        }
        for _ in 0..300 {
            game.step();
        }
        for relay in 0..2 {
            // The departures precede ten minutes of frames, past the RAM cache.
            let ordering = game.relays[relay]
                .rooms
                .get_mut(&[5; 16])
                .unwrap()
                .ordering
                .as_mut()
                .unwrap();
            let mut departures = Vec::new();
            let mut cursor = 1;
            while cursor < ordering.next_seq {
                let page = ordering.history_page(cursor, 32).unwrap();
                cursor += page.len() as u64;
                departures.extend(
                    page.into_iter()
                        .filter(|entry| entry[0] == DEPARTURE_EVENT)
                        .map(|entry| entry[13..].to_vec()),
                );
            }
            assert_eq!(departures, [[0, 1], [1, 1]], "relay {relay}");
        }
    }

    #[test]
    fn a_relay_names_another_relays_silent_player_once_that_relay_reports_it() {
        let told = |game: &mut Match, relay: usize| {
            let clock = game.clock(relay);
            told_silent(&mut game.relays[relay], &mut game.clients[relay], clock)
        };
        let mut game = Match::new(false);
        // Relay B tells A nothing, as an older relay: however long B's
        // player is silent, A names nobody.
        game.untold = true;
        game.play();
        for _ in 0..SILENT_NOTICE_MS / 1000 + 2 {
            game.now += 999;
            game.step();
        }
        assert_eq!(told(&mut game, 0), 0);
        // Once B tells, A names B's silent player until B hears it again.
        game.untold = false;
        for _ in 0..SILENCE_FORWARD_MS + LINK_MS {
            game.step();
        }
        assert_eq!(told(&mut game, 0), 0b10);
        assert_eq!(told(&mut game, 1), 0);
        for _ in 0..SILENCE_FORWARD_MS + LINK_MS {
            game.step();
        }
        assert_eq!(told(&mut game, 0), 0);
    }

    /// VERA: a relay names another relay's player who cannot keep up once
    /// that relay reports it, as the player's own relay does at once.
    #[test]
    fn a_relay_names_another_relays_player_behind_once_that_relay_reports_it() {
        use OrderPace::*;
        let behind = |game: &mut Match, relay: usize| {
            let clock = game.clock(relay);
            probe_status(&mut game.relays[relay], &mut game.clients[relay], clock).behind_sources
        };
        let mut game = Match::new(false);
        game.play();
        for _ in 0..=BEHIND_NOTICE_MS / 1000 {
            game.pace(1, CatchingUp, 50, Some(5_000));
            game.now += 999;
            game.step();
        }
        game.pace(1, Behind, 40, Some(40_000));
        assert_eq!([behind(&mut game, 0), behind(&mut game, 1)], [0, 0b10]);
        for _ in 0..SILENCE_FORWARD_MS + LINK_MS {
            game.step();
        }
        assert_eq!(behind(&mut game, 0), 0b10);
        for _ in 0..=BEHIND_CLEAR_MS / 1000 {
            game.pace(1, KeepingUp, 45, Some(5_000));
            game.now += 999;
            game.step();
        }
        for _ in 0..SILENCE_FORWARD_MS + LINK_MS {
            game.step();
        }
        assert_eq!([behind(&mut game, 0), behind(&mut game, 1)], [0, 0]);
    }

    #[test]
    fn a_relay_departs_a_silent_relays_players_as_lost_and_plays_on() {
        let mut game = Match::new(false);
        game.play();
        // Relay B restarts: its link counts from 1 again, which A's replay
        // window refuses, and its files keep it from recreating the room. A
        // never hears from B again; A's player stays.
        let link = &game.relays[0].rooms[&[5; 16]]
            .federation
            .as_ref()
            .unwrap()
            .links[0];
        let ((_, heard), sealed) = (link.echo.unwrap(), link.sealed);
        let keepalive = heard + 150_000;
        pull(&mut game.relays[0], &mut game.clients[0], 1, keepalive);
        for (now_ms, merged) in [(heard + ABSENT_MS - 1, false), (heard + ABSENT_MS, true)] {
            game.relays[0].drain_federation(now_ms, unix(now_ms));
            game.relays[0].advance_clock(now_ms, unix(now_ms));
            let ordering = game.ordering(0);
            assert_eq!(ordering.head == ordering.sealed, merged);
            assert!(ordering.finished_at.is_none(), "relay A's player plays on");
        }
        let ordering = game.relays[0]
            .rooms
            .get_mut(&[5; 16])
            .unwrap()
            .ordering
            .as_mut()
            .unwrap();
        let mut departures = Vec::new();
        let mut cursor = 1;
        while cursor < ordering.next_seq {
            let page = ordering.history_page(cursor, 32).unwrap();
            cursor += page.len() as u64;
            departures.extend(
                page.into_iter()
                    .filter(|entry| entry[0] == DEPARTURE_EVENT)
                    .map(|entry| (read_u32(&entry, 9).unwrap(), entry[13..].to_vec())),
            );
        }
        assert_eq!(
            departures,
            [(sealed + 1, vec![1, 1])],
            "after B's last seal"
        );
    }

    #[test]
    fn link_entries_cross_twice_and_go_again_only_once_overdue() {
        let mut game = Match::new(false);
        let healthy = game.play();
        for _ in 0..500 {
            game.step();
        }
        assert_eq!(
            game.carried.map(|sent| sent.len()),
            [LINK_COPIES; 2],
            "one command each way"
        );
        // Both copies of relay A's command are lost. B ignores A's later
        // packets until A sends it again, a round trip and margin later.
        let mut game = Match::new(false);
        game.lose = LINK_COPIES;
        let latency = game.play();
        for _ in 0..500 {
            game.step();
        }
        let sent = &game.carried[0];
        assert_eq!(sent.len(), 2 * LINK_COPIES);
        let overdue = 2 * LINK_MS + RESEND_MARGIN_MS;
        assert!(
            (overdue..=overdue + 2).contains(&(sent[LINK_COPIES] - sent[0])),
            "sent again {} ms later",
            sent[LINK_COPIES] - sent[0]
        );
        assert_eq!(latency[0], healthy[0]);
        assert_eq!(game.stream(0), game.stream(1));
    }

    #[test]
    fn different_federated_start_agreements_refuse_both_players_promptly() {
        let mut game = Match::with_agreements(false, [true; 2], [[7; 32], [8; 32]]);
        for _ in 0..400 {
            game.step();
        }
        for relay in 0..2 {
            let ordering = game.ordering(relay);
            assert!(ordering.starts_at.is_none() && ordering.finished_at.is_some());
            assert_eq!(ordering.head, 0, "no gameplay frame may be published");
            let clock = game.clock(relay);
            assert!(matches!(
                pull(&mut game.relays[relay], &mut game.clients[relay], 1, clock).as_slice(),
                [OrderEvent::Error {
                    code: OrderError::AgreementMismatch,
                    ..
                }]
            ));
            let mut bytes = Vec::new();
            let cert = certificate(&game.relays[relay].key, 3, 2000);
            let agreement = game.clients[relay].ordering.as_ref().unwrap().agreement;
            game.clients[relay]
                .configure_ordering(&cert, agreement, &mut bytes)
                .unwrap();
            assert!(matches!(
                events(
                    &mut game.relays[relay],
                    &mut game.clients[relay],
                    &bytes,
                    clock
                )
                .as_slice(),
                [OrderEvent::Error {
                    code: OrderError::AgreementMismatch,
                    ..
                }]
            ));
            bytes.clear();
            game.clients[relay]
                .test_uplink(None, clock, &mut bytes)
                .unwrap();
            assert!(matches!(
                events(
                    &mut game.relays[relay],
                    &mut game.clients[relay],
                    &bytes,
                    clock
                )
                .as_slice(),
                [OrderEvent::Error {
                    code: OrderError::AgreementMismatch,
                    ..
                }]
            ));
        }
        // Empty journals are reclaimed, but the refusal remains a tombstone.
        game.step();
        assert!(game.ordering(0).journal.is_none() && game.ordering(1).journal.is_none());
    }

    #[test]
    fn a_late_different_ready_refuses_a_previously_unready_federated_relay() {
        let mut game = Match::build(false, [true, false]);
        for _ in 0..400 {
            game.step();
        }
        assert!(game.ordering(0).finished_at.is_none());
        let clock = game.clock(1);
        let key = game.relays[1].key.clone();
        let mut bytes = Vec::new();
        game.clients[1]
            .configure_ordering(&certificate(&key, 3, 2000), [8; 32], &mut bytes)
            .unwrap();
        events(&mut game.relays[1], &mut game.clients[1], &bytes, clock);
        for _ in 0..400 {
            game.step();
        }
        for relay in 0..2 {
            assert!(game.ordering(relay).starts_at.is_none());
            let clock = game.clock(relay);
            assert!(matches!(
                pull(&mut game.relays[relay], &mut game.clients[relay], 1, clock).as_slice(),
                [OrderEvent::Error {
                    code: OrderError::AgreementMismatch,
                    ..
                }]
            ));
        }
    }

    #[test]
    fn a_follower_hearing_another_link_version_cancels_the_startup() {
        // The follower's player has sent Ready, or not yet. The coordinator's
        // first packet comes as a marked relay of this version, or as a relay
        // of another link version.
        for (ready, digit) in [
            ([true; 2], MARKED_LINK_MAGIC[2]),
            ([true, false], MARKED_LINK_MAGIC[2]),
            ([true; 2], b'9'),
            ([true, false], b'9'),
        ] {
            let mut game = Match::build(false, ready);
            let clock = game.clock(0);
            let mut bytes = game.relays[0]
                .drain_federation(clock, unix(clock))
                .remove(0)
                .bytes;
            bytes[2] = digit;
            let signed = bytes.len() - MAC_LEN;
            let federation = game.relays[0].rooms[&[5; 16]].federation.as_ref().unwrap();
            let tag = federation
                .link
                .mac(LINK_DOMAIN, &bytes[..signed])
                .finalize();
            bytes[signed..].copy_from_slice(&tag.into_bytes());
            let clock = game.clock(1);
            assert_eq!(
                game.relays[1]
                    .process_at(game.addresses[0], &bytes, unix(clock), clock)
                    .map(|_| ()),
                Err(RelayError::Malformed)
            );
            assert!(ready[1] || game.relays[1].closed_startups.contains(&[5; 16]));
            for _ in 0..400 {
                game.step();
            }
            for relay in (0..2).filter(|&relay| ready[relay]) {
                let ordering = game.ordering(relay);
                assert!(
                    ordering.starts_at.is_none() && ordering.finished_at.is_some(),
                    "relay {relay}, ready {ready:?}, digit {digit}"
                );
            }
        }
    }

    #[test]
    fn pace_history_forwarded_copies_do_not_extend_or_rewind_a_sample() {
        let mut game = Match::new(false);
        let mut send = |pace: OrderPace, at: u64, age: u32| {
            let mut entry = vec![1, 1, pace as u8];
            entry.extend_from_slice(&35u16.to_le_bytes());
            entry.extend_from_slice(&8_000u32.to_le_bytes());
            entry.extend_from_slice(&age.to_le_bytes());
            let sender = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
            let packet = sender
                .federation
                .as_mut()
                .unwrap()
                .packet(0, PACE_KIND, &entry)
                .unwrap();
            game.relays[0]
                .process_at(game.addresses[1], &packet.bytes, unix(at), at)
                .unwrap();
            game.ordering(0).sources[1].pace.unwrap()
        };
        send(OrderPace::Behind, 1000, 0);
        // A delayed second forwarding of the same sample is not new evidence.
        let repeated = send(OrderPace::Behind, 3600, 500);
        assert!(repeated.measured_rate(45).is_none());
        send(OrderPace::KeepingUp, 4000, 0);
        let older = send(OrderPace::Behind, 4100, 900);
        assert_eq!(older.pace, OrderPace::KeepingUp);
        send(OrderPace::Behind, 5000, 0);
        send(OrderPace::Behind, 6000, 0);
        assert_eq!(send(OrderPace::Behind, 7000, 0).measured_rate(45), Some(31));
    }

    #[test]
    fn the_coordinator_refuses_a_forwarded_pace_it_cannot_name() {
        let mut game = Match::new(false);
        let federation = game.relays[1]
            .rooms
            .get_mut(&[5; 16])
            .unwrap()
            .federation
            .as_mut()
            .unwrap();
        // `[count][source][pace][frames_per_second u16][tick_micros u32][age_ms u32]`.
        let mut payload = [1, 1, 2, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let named = federation.packet(0, PACE_KIND, &payload).unwrap();
        payload[2] = 3;
        let unnamed = federation.packet(0, PACE_KIND, &payload).unwrap();
        let clock = game.clock(0);
        for (datagram, result) in [(named, Ok(())), (unnamed, Err(RelayError::Malformed))] {
            assert_eq!(
                game.relays[0]
                    .process_at(game.addresses[1], &datagram.bytes, unix(clock), clock)
                    .map(|_| ()),
                result
            );
        }
    }

    #[test]
    fn a_ready_under_a_roster_homing_other_sources_than_the_certificate_is_refused() {
        // Relay A homes both sources the certificate signs, B a third.
        let keys = [SecretKey::new([11; 32]), SecretKey::new([12; 32])];
        let address = |last| SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, last), 5000);
        let roster = sign_federation_roster(
            [5; 16],
            &[(address(1), 0b011, &keys[0]), (address(2), 0b100, &keys[1])],
            &SecretKey::new([9; 32]),
        )
        .unwrap();
        let mut relay = RelayServer::new(keys[0].clone(), 2);
        let mut player = client(&keys[0], 0);
        player.set_federation(&roster).unwrap();
        connect(&mut relay, &mut player, 0);
        let mut bytes = Vec::new();
        player
            .configure_ordering(&certificate(&keys[0], 0b011, 2000), [7; 32], &mut bytes)
            .unwrap();
        assert!(matches!(
            events(&mut relay, &mut player, &bytes, 0).as_slice(),
            [OrderEvent::Error {
                code: OrderError::AgreementMismatch,
                ..
            }]
        ));
        assert!(relay.rooms[&[5; 16]].ordering.is_none());
    }

    #[test]
    fn a_start_whose_coordinator_never_answers_cancels_at_the_loading_limit() {
        // The coordinator's only player never became ready, so it has no
        // ordering room and, once that player's tickets lapse, no hop room.
        let mut game = Match::build(false, [false, true]);
        let limit = game.ordering(1).created_ms + LOADING_LIMIT_MS;
        for now_ms in [limit - 1, limit] {
            game.relays[1].advance_clock(now_ms, unix(now_ms));
            game.relays[1].drain_federation(now_ms, unix(now_ms));
        }
        let ordering = game.ordering(1);
        assert!(ordering.starts_at.is_none() && ordering.finished_at == Some(limit));
    }

    #[test]
    fn a_coordinator_that_retired_its_startup_cancels_a_follower_ready_later() {
        // Only the coordinator's player is ready, under a certificate that
        // expires unstarted at 100 s. Its ticket keeps the hop room.
        let mut game = Match::build(false, [false; 2]);
        let mut bytes = Vec::new();
        let cert = certificate(&game.relays[0].key, 3, unix(100_000));
        game.clients[0]
            .configure_ordering(&cert, [7; 32], &mut bytes)
            .unwrap();
        let clock = game.clock(0);
        events(&mut game.relays[0], &mut game.clients[0], &bytes, clock);
        game.now = 100_000 - 1;
        game.step();
        assert!(game.relays[0].rooms[&[5; 16]].ordering.is_none());
        // The follower's player is first ready after that, under a renewed
        // certificate.
        let cert = certificate(&game.relays[1].key, 3, 2000);
        game.clients[1]
            .configure_ordering(&cert, [7; 32], &mut bytes)
            .unwrap();
        let clock = game.clock(1);
        events(&mut game.relays[1], &mut game.clients[1], &bytes, clock);
        assert!(game.ordering(1).finished_at.is_none());
        for _ in 0..400 {
            game.step();
        }
        let ordering = game.ordering(1);
        assert!(ordering.starts_at.is_none() && ordering.finished_at.is_some());
    }

    #[test]
    fn a_lost_link_copy_costs_no_frame() {
        assert_eq!(Match::new(true).play(), Match::new(false).play());
    }

    #[test]
    fn only_the_coordinator_cancels_a_federated_start() {
        let mut game = Match::new(false);
        game.leave(1);
        for _ in 0..400 {
            game.step();
        }
        for relay in 0..2 {
            let ordering = game.ordering(relay);
            assert!(ordering.starts_at.is_none() && ordering.finished_at.is_some());
        }
        // The start is already crossing the link when relay B's player leaves.
        let mut game = Match::new(false);
        while game.ordering(0).starts_at.is_none() {
            game.step();
        }
        game.leave(1);
        for _ in 0..1000 {
            game.step();
        }
        assert!(game.ordering(0).head > 1, "relay A's player keeps playing");
        let streams = [game.stream(0), game.stream(1)];
        assert_eq!(streams[0], streams[1]);
        let first = streams[0]
            .iter()
            .find_map(|&(_, frame, entry)| entry.map(|e| (frame, e)));
        assert_eq!(
            first,
            Some((1, (1, 0))),
            "a frame-1 departure, as on one relay"
        );
    }

    #[test]
    fn a_player_who_was_never_ready_ends_the_start_on_both_relays() {
        for leaver in 0..2 {
            let other = 1 - leaver;
            let mut game = Match::build(false, [leaver != 0, leaver != 1]);
            game.leave(leaver);
            for _ in 0..400 {
                game.step();
            }
            let ordering = game.ordering(other);
            assert!(
                ordering.starts_at.is_none() && ordering.finished_at.is_some(),
                "relay {other} waits for relay {leaver}'s player"
            );
        }
    }

    #[test]
    fn relays_admit_only_their_own_players_under_an_unchanged_roster() {
        let keys = [SecretKey::new([11; 32]), SecretKey::new([12; 32])];
        let addresses = [
            SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 5000),
            SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 2), 5000),
        ];
        let roster = sign_federation_roster(
            [5; 16],
            &[(addresses[0], 1, &keys[0]), (addresses[1], 2, &keys[1])],
            &SecretKey::new([9; 32]),
        )
        .unwrap();
        let admit = |key: &SecretKey, source: u8, roster: &[u8]| {
            let mut relay = RelayServer::new(key.clone(), 2);
            let mut player = client(key, source);
            player.set_federation(roster).unwrap();
            let mut bytes = Vec::new();
            player.probe(&mut bytes).unwrap();
            let challenge = relay
                .process_at(endpoint(&player), &bytes, unix(0), 0)
                .unwrap()
                .remove(0);
            let ServerEvent::Challenge(cookie) = player.receive(&challenge.bytes).unwrap() else {
                panic!("challenge");
            };
            player.confirm(cookie, &mut bytes).unwrap();
            relay
                .process_at(endpoint(&player), &bytes, unix(0), 0)
                .map(|_| ())
        };
        assert!(admit(&keys[0], 0, &roster).is_ok());
        assert_eq!(
            admit(&keys[1], 0, &roster),
            Err(RelayError::Authentication),
            "source 0 is homed on A"
        );
        let mut swapped = roster.clone();
        swapped[ROSTER_HEADER + 6] = 2;
        swapped[ROSTER_HEADER + ROSTER_ENTRY + 6] = 1;
        assert_eq!(
            admit(&keys[1], 0, &swapped),
            Err(RelayError::Authentication),
            "a player cannot rehome itself in the signed table"
        );
    }
}
