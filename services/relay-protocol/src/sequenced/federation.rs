//! Regional relay federation. The lobby homes each player on a nearby relay.
//! Every relay seals its own players' commands at the shared frame deadlines
//! and sends those contributions to the other relays of the match; each then
//! emits the same merged stream to its own players. An own command waits one
//! way to the farthest relay instead of a round trip to one central relay.
//! Player DATA crosses the same links. Synchronized pause is not federated.
//! Pacing is: the others forward their players' pace reports to the
//! coordinator, whose rate changes reach them as entries in frame order.
//! So are checksums: the others forward their players' reports, and only
//! the coordinator compares them and decides a desync. Every relay tells
//! every other when it last heard its players, so each can name a silent
//! one to its own (README "Silence").

use super::*;

mod commands;
#[cfg(feature = "federation-fec")]
mod fec;
mod frame;
mod outcome;
#[cfg(feature = "federation-fec")]
pub use fec::FederationFec;
use frame::{Contribution, Header, Receipts, Setup};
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
// together: this version is VF3L unmarked and VF4L marked. Bump the version
// whenever the layout or meaning of an existing link kind changes: the FRAME
// header and its entries, a coordinator control batch, DATA, PACE, CHECKSUM or
// SILENCE. A bump moves both magics to digits no build has used (VF5L and VF6L
// next; docs/en/lobby-protocol.md names the marked one), so no two versions share
// a digit. A relay refuses a packet it cannot read: one refused FRAME stalls
// the merged stream, and refused reports leave desyncs and slow players
// unnoticed. Only a new kind whose loss changes no result needs no bump;
// SILENCE_KIND was one, as an older relay only leaves that silence untold. The
// 32-byte link header and LINK_DOMAIN stay the same in every version, so a
// relay authenticates another version's packet and refuses the startup.
const LINK_DOMAIN: &[u8] = b"VERA20k relay federation link v1\0";
const LINK_MAGIC: &[u8; 4] = b"VF3L";
const MARKED_LINK_MAGIC: &[u8; 4] = b"VF4L";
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
// During loading the coordinator sends every 50 ms.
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
// (README "Silence"): source, LE age u32. VF3L/VF4L include Behind in
// the same report. Kind 5 stays reserved.
const SILENCE_KIND: u8 = 4;
const SILENCE_FORWARD_MS: u64 = 500;
const SILENCE_ENTRY: usize = 5;
const ENTRY_HEADER: usize = 15;
// A seal sends at once; this only paces startup, acks and clock samples.
const LINK_INTERVAL_MS: u64 = 50;
// New entries and retries go out twice, so one lost datagram costs no
// frame. A seal with no new work goes once, even if it carries a repeat.
const LINK_COPIES: usize = 2;
const LINK_PACKETS: usize = 4;
// Include entry headers in the history budget. Preserve space for new entries.
const PIGGYBACK_BYTES: usize = 150;
// Cover two maximum-size ordinary entries, but never let a single large
// entry bypass its separate loss, timing and credit checks.
const HISTORY_BYTES: usize = 2 * PIGGYBACK_BYTES;
const REPEAT_WINDOW_MS: u64 = 150;
const FRAME_ENTRY_BYTES: usize = MAX_DATAGRAM - LINK_HEADER - MAC_LEN - frame::MAX_HEADER;
// Optional large history gets at most one second of credit per direction.
const LARGE_REPEAT_BYTES_PER_SECOND: u64 = 1500;
// Large history may outlast a request for faster seals. An RTT spike
// suspends this extra traffic for the same window.
const LARGE_REPEAT_HOLD_MS: u64 = 4000;
// About one turn above the recent minimum suggests queueing.
const HISTORY_RTT_RISE_MS: u64 = 64;
const LONG_RTT_MS: u64 = 100;
// A normal 15 Hz stream already provides a clock and ACK every 66-67 ms.
// Between seals add a second chance near mid-turn on a fragile link.
const IDLE_INTERVAL_MS: u64 = 100;
const FAST_INTERVAL_MS: u64 = 36;
const BUSY_REPEAT_WINDOW_MS: u64 = 3 * FAST_INTERVAL_MS;
const REQUEST_REFRESH: u8 = 32;
const REFRESH_HOLD_MS: u64 = 2000;
// A round-trip excursion of half a startup heartbeat leaves little
// slack to recover a missing seal within the next turn.
const RTT_EXCURSION_MS: u64 = LINK_INTERVAL_MS / 2;
// Ignore reordering within one send pass or between closely spaced seals.
const GAP_REORDER_MS: u64 = 16;
// Without a gap report, allow a round trip and up to one idle interval.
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

/// The lobby's roster signing, for this crate's tests. Relay keys never
/// reach clients; the coordinator is the first relay.
#[cfg(test)]
fn sign_federation_roster(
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
    allow_extra_history: bool,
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

// Every retained body has already passed authentication, size and entry checks.
// Keep one maximal contiguous span per starting cursor, including empty seals.
const REORDER_LIMIT: usize = 32;

struct BufferedFrame {
    end: u64,
    sealed: u32,
    body: Box<[u8]>,
}

/// One optional extension of an already scheduled seal. Entries stay in
/// the normal outbox and the original retry deadline never moves.
#[derive(Default)]
struct LargeRepeat {
    loss_until: u64,
    resume_at: u64,
    // End cursor of the newest flight already considered for a repeat.
    through: u64,
    // Virtual finish time at the allowed byte rate, not a send deadline.
    paid_until: u64,
}

impl LargeRepeat {
    fn spend(&mut self, now: u64, bytes: usize) -> bool {
        let cost = (bytes as u64 * 1000).div_ceil(LARGE_REPEAT_BYTES_PER_SECOND);
        let finish = self.paid_until.max(now).saturating_add(cost);
        if finish.saturating_sub(now) > 1000 {
            return false;
        }
        self.paid_until = finish;
        true
    }
}

// Logical bytes determine which history is eligible. Wire bytes determine
// what fits alongside new work and what an extension costs.
enum RepeatBudget {
    Ordinary { room: usize, expand: bool },
    Extended,
}

struct Link {
    index: u8,
    endpoint: SocketAddrV4,
    sources: u32,
    sent: u64,
    received: ReplayWindow,
    // Our contributions this relay holds; theirs we hold.
    receipts: Receipts,
    inbox_next: u64,
    pending_frames: BTreeMap<u64, BufferedFrame>,
    // Our first contribution not yet sent, and (end, time) of each send of
    // entries this relay has not acknowledged.
    sent_next: u64,
    flights: VecDeque<(u64, u64)>,
    large_repeat: LargeRepeat,
    // On a struggling direction keep the extra history for completing
    // the frame at the original 150-byte boundary.
    same_frame_until: u64,
    // Our latest FRAME send time echoed by the peer, in our clock.
    echoed_ms: u64,
    // At most one early resend per missing outbound entry, and one prompt
    // acknowledgement per missing inbound entry.
    retried_at_ack: Option<u64>,
    reported_gap: Option<u64>,
    #[cfg(feature = "federation-fec")]
    fec: Option<Box<fec::State>>,
    // Silent past a player's limit after the start; its sources departed.
    lost: bool,
    // It reports when it last heard its players.
    reports_silence: bool,
    // Its players it last named as unable to keep up.
    behind: u32,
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
    // (round trip, their clock minus ours), best sample wins.
    samples: Vec<(u64, i64)>,
    next_sample: usize,
    last_sent: Option<(u64, u32)>,
    // Cumulative cursor carried by our last FRAME, including a piggybacked ACK.
    last_ack_sent: u64,
    // Local request deadline and the peer's last request flag. Only
    // locally observed loss or jitter can extend our own request.
    request_until: u64,
    refresh: bool,
}

impl Link {
    fn remember(&mut self, first: u64, end: u64, sealed: u32, body: &[u8]) {
        if let Some(old) = self.pending_frames.get(&first) {
            if (end, sealed) <= (old.end, old.sealed) {
                return;
            }
        } else if self.pending_frames.len() >= REORDER_LIMIT {
            // Never withdraw a selective acknowledgement. Overflow stays
            // unacknowledged and recoverable through the normal retry path.
            return;
        }
        self.pending_frames.insert(
            first,
            BufferedFrame {
                end,
                sealed,
                body: body.into(),
            },
        );
    }

    fn interval(&self, now: u64, sealing: bool, rtt: Option<u64>) -> u64 {
        if !sealing || self.sealed == 0 {
            return LINK_INTERVAL_MS;
        }
        // Even a peer with no orders must keep its seals flowing. Refresh
        // both ways during local trouble, and once for a newly advanced ACK.
        if now < self.request_until
            || self.inbox_next > self.last_ack_sent
            || (self.refresh
                && self
                    .echo
                    .is_some_and(|(_, at)| now.saturating_sub(at) < REFRESH_HOLD_MS))
            || (rtt.is_some_and(|rtt| rtt >= LONG_RTT_MS)
                && self
                    .flights
                    .back()
                    .is_some_and(|&(_, at)| now.saturating_sub(at) < REPEAT_WINDOW_MS))
        {
            return FAST_INTERVAL_MS;
        }
        if !self.pending_frames.is_empty() || !self.flights.is_empty() {
            return LINK_INTERVAL_MS;
        }
        IDLE_INTERVAL_MS
    }

    fn best_sample(&self) -> Option<(u64, i64)> {
        self.samples.iter().copied().min_by_key(|&(rtt, _)| rtt)
    }

    fn limit_history(&mut self, now: u64, rtt: u64) {
        self.same_frame_until = now.saturating_add(rtt.saturating_mul(2));
    }

    /// Only a FRAME with no new work can also carry large entries.
    /// Stay inside the latest flight even if several older flights still fit.
    fn extend_repeat(
        &mut self,
        outbox: &VecDeque<Contribution>,
        base: u64,
        now: u64,
        normal: u64,
    ) -> u64 {
        let Some(&(end, sent)) = self.flights.back() else {
            return normal;
        };
        if end <= self.large_repeat.through
            || now < self.large_repeat.resume_at
            || now >= self.large_repeat.loss_until
            || !(FAST_INTERVAL_MS..REPEAT_WINDOW_MS).contains(&now.saturating_sub(sent))
        {
            return normal;
        }
        self.large_repeat.through = end;
        let start = self
            .flights
            .iter()
            .rev()
            .nth(1)
            .map_or(base, |&(end, _)| end);
        let first = self
            .repeat_from(outbox, base, now, RepeatBudget::Extended)
            .max(start);
        if first >= normal {
            return normal;
        }
        let entries = outbox.range((first - base) as usize..(end - base) as usize);
        if !entries
            .clone()
            .any(|entry| entry.original_len > PIGGYBACK_BYTES)
        {
            return normal;
        }
        let bytes = entries.map(|entry| entry.wire.len()).sum();
        if self.large_repeat.spend(now, bytes) {
            first
        } else {
            normal
        }
    }

    /// Reuse a scheduled packet even when the next turn has new orders.
    /// Include a contiguous suffix only. Never delay or split new data to
    /// make room for a repeat, and never move the original retry deadline.
    fn repeat_from(
        &self,
        outbox: &VecDeque<Contribution>,
        base: u64,
        now: u64,
        budget: RepeatBudget,
    ) -> u64 {
        let mut first = self.sent_next;
        let same_frame = now < self.same_frame_until
            && matches!(budget, RepeatBudget::Ordinary { expand: true, .. });
        // Packets with new entries go out twice. Under pressure, leave
        // older repeats to the single-copy refreshes.
        let window = if same_frame && self.sent_next < base + outbox.len() as u64 {
            BUSY_REPEAT_WINDOW_MS
        } else {
            REPEAT_WINDOW_MS
        };
        let (mut wire, mut logical, max_entry) = match budget {
            RepeatBudget::Ordinary { room, expand } => {
                let total = if expand {
                    HISTORY_BYTES
                } else {
                    PIGGYBACK_BYTES
                };
                (room, total, PIGGYBACK_BYTES)
            }
            RepeatBudget::Extended => (FRAME_ENTRY_BYTES, usize::MAX, usize::MAX),
        };
        for i in (0..self.flights.len()).rev() {
            let (end, sent) = self.flights[i];
            if now.saturating_sub(sent) >= window {
                break;
            }
            let start = if i == 0 {
                self.receipts.next
            } else {
                self.flights[i - 1].0.max(self.receipts.next)
            };
            for cursor in (start..end).rev() {
                if self.receipts.includes(cursor) {
                    return first;
                }
                let entry = &outbox[(cursor - base) as usize];
                if entry.wire.len() > wire || entry.original_len > logical.min(max_entry) {
                    return first;
                }
                // On an impaired link never cross a frame boundary with
                // the extra allowance. Keep the ordinary byte budget.
                if same_frame
                    && logical - entry.original_len < HISTORY_BYTES - PIGGYBACK_BYTES
                    && first < self.sent_next
                    && entry.frame != outbox[(first - base) as usize].frame
                {
                    return first;
                }
                first = cursor;
                wire -= entry.wire.len();
                logical -= entry.original_len;
            }
        }
        first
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
    // This relay's sealed contributions from `outbox_base`.
    outbox: VecDeque<Contribution>,
    outbox_base: u64,
    // When a follower last moved its start toward the coordinator's.
    slewed_ms: u64,
    // When a follower last forwarded its players' pace reports.
    paces_sent_ms: Option<u64>,
    // When this relay last told the others when it heard its players.
    silence_sent_ms: Option<u64>,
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
                receipts: Receipts::default(),
                inbox_next: 0,
                pending_frames: BTreeMap::new(),
                sent_next: 0,
                flights: VecDeque::new(),
                large_repeat: LargeRepeat::default(),
                same_frame_until: 0,
                echoed_ms: 0,
                retried_at_ack: None,
                reported_gap: None,
                #[cfg(feature = "federation-fec")]
                fec: None,
                lost: false,
                reports_silence: false,
                behind: 0,
                sealed: 0,
                ready: 0,
                agreement: [0; 32],
                cancelled: false,
                start_at: 0,
                heard_started: None,
                echo: None,
                samples: Vec::with_capacity(CLOCK_SAMPLES),
                next_sample: 0,
                last_sent: None,
                last_ack_sent: 0,
                request_until: 0,
                refresh: false,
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
        self.outbox
            .push_back(Contribution::new(frame, source, batch_id, opaque));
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
                let slowest = self
                    .links
                    .iter()
                    .map(|link| {
                        link.best_sample()
                            .map_or(UNMEASURED_LINK_MS, |(rtt, _)| rtt)
                    })
                    .max()
                    .unwrap_or(0);
                ordering.starts_at = Some(now_ms + START_DELAY_MS + slowest);
            }
            return;
        }
        let Some(coordinator) = self.links.iter().find(|link| link.index == 0) else {
            return;
        };
        let (Some((_, offset)), true) = (coordinator.best_sample(), coordinator.start_at != 0)
        else {
            return;
        };
        let target = (i128::from(coordinator.start_at) - i128::from(offset)).max(0) as u64;
        // At most a millisecond per elapsed millisecond, however often this
        // relay passes: its frame clock runs at most double speed, or stands,
        // while it converges.
        let step = now_ms.saturating_sub(self.slewed_ms);
        self.slewed_ms = now_ms;
        ordering.starts_at = Some(match ordering.starts_at {
            None => target,
            Some(start) if start < target => target.min(start + step),
            Some(start) => target.max(start.saturating_sub(step)),
        });
    }

    /// Link packets due this pass: at each new seal, and otherwise paced.
    /// Retry the unacknowledged prefix on evidence of a gap or on timeout.
    pub(super) fn frames(&mut self, view: &LinkView, now_ms: u64) -> Vec<ForwardDatagram> {
        let mut output = Vec::new();
        let outbox_end = self.outbox_base + self.outbox.len() as u64;
        let held = self
            .links
            .iter()
            .filter(|link| !link.lost)
            .map(|link| link.receipts.next)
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
                .is_some_and(|&(end, _)| end <= link.receipts.next)
            {
                link.flights.pop_front();
            }
            let rtt = link.best_sample().map(|(rtt, _)| rtt);
            let overdue = rtt.unwrap_or(UNMEASURED_LINK_MS) + RESEND_MARGIN_MS;
            // A later FRAME reached the peer, but its cumulative ACK still
            // falls inside this flight. Reuse the normal ordered retry path.
            let resend = link.flights.front().is_some_and(|&(_, at)| {
                now_ms.saturating_sub(at) >= overdue
                    || (link.retried_at_ack != Some(link.receipts.next)
                        && link.echoed_ms.saturating_sub(at) >= GAP_REORDER_MS)
            });
            if !resend
                && link.last_sent.is_some_and(|(at, sealed)| {
                    sealed == view.sealed
                        && now_ms.saturating_sub(at) < link.interval(now_ms, view.sealed != 0, rtt)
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
            let mut header = Header {
                flags: (if view.cancelled { CANCEL_START } else { 0 })
                    | if now_ms < link.request_until {
                        REQUEST_REFRESH
                    } else {
                        0
                    }
                    | if self.adjudicated {
                        view.adjudicated_flags
                    } else {
                        0
                    },
                ack: link.inbox_next,
                sent: now_ms,
                echo: echo_ms,
                hold: echo_hold,
                // Both peers have evidence of a running match before omitting
                // the start time. A follower missing the start still gets it.
                setup: (view.sealed == 0 || link.sealed == 0 || view.cancelled).then_some(Setup {
                    ready: view.ready & self.local,
                    start_at,
                    agreement: view.agreement,
                }),
                sack: link.selective(),
                ..Header::default()
            };
            // Splitting may change both the first cursor and the seal width.
            // Reserve their largest encodings before packing any entries.
            let capacity = FRAME_ENTRY_BYTES;
            let receipts = link.receipts;
            let sent_next = link.sent_next;
            let sent_from = if resend { receipts.next } else { sent_next };
            // Repair the oldest flight and holes proven by later receipts.
            // Newer flights missing no known data retain their own timers.
            let repair_end = if resend {
                let covered = if receipts.bits == 0 {
                    receipts.next
                } else {
                    receipts.next + u64::from(65 - receipts.bits.leading_zeros())
                };
                link.flights[0].0.max(covered)
            } else {
                0
            };
            let mut repaired_to = sent_from;
            let mut first = sent_from;
            if !resend && rtt.is_some_and(|rtt| rtt >= LONG_RTT_MS) && !link.flights.is_empty() {
                let mut room = capacity;
                for entry in self.outbox.range((sent_from - self.outbox_base) as usize..) {
                    room = room.saturating_sub(entry.wire.len());
                    if room == 0 {
                        break;
                    }
                }
                first = link.repeat_from(
                    &self.outbox,
                    self.outbox_base,
                    now_ms,
                    RepeatBudget::Ordinary {
                        room,
                        expand: view.allow_extra_history,
                    },
                );
                if view.allow_extra_history && sent_next == outbox_end {
                    first = link.extend_repeat(&self.outbox, self.outbox_base, now_ms, first);
                }
            }
            for _ in 0..LINK_PACKETS {
                let mut entries = Vec::new();
                let mut count = 0u8;
                let mut next = first;
                while next < outbox_end && count < u8::MAX {
                    if resend && next < sent_next && (next >= repair_end || receipts.includes(next))
                    {
                        break;
                    }
                    let entry = &self.outbox[(next - self.outbox_base) as usize].wire;
                    if entries.len() + entry.len() > capacity {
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
                    self.outbox[(next - self.outbox_base) as usize].frame - 1
                };
                header.first = first;
                header.sealed = sealed;
                header.count = count;
                let payload = header.encode(&entries);
                let copies = if next <= sent_from { 1 } else { LINK_COPIES };
                for _ in 0..copies {
                    if let Ok(datagram) = self.packet(position, FRAME_KIND, &payload) {
                        output.push(datagram);
                    }
                }
                first = next;
                if resend {
                    repaired_to = first.min(repair_end);
                    while first < repair_end && receipts.includes(first) {
                        first += 1;
                    }
                    if first >= repair_end {
                        first = first.max(sent_next);
                    }
                }
                if first == outbox_end {
                    break;
                }
            }
            let link = &mut self.links[position];
            if resend {
                if link.retried_at_ack == Some(receipts.next) {
                    // A second repair at one cursor has already waited for
                    // the normal timeout. Keep the repair itself unchanged.
                    link.limit_history(now_ms, rtt.unwrap_or(UNMEASURED_LINK_MS));
                }
                link.retried_at_ack = Some(receipts.next);
                link.large_repeat.loss_until = now_ms.saturating_add(LARGE_REPEAT_HOLD_MS);
                link.large_repeat.through = sent_next;
                for (end, sent) in &mut link.flights {
                    *sent = now_ms;
                    if *end >= repaired_to {
                        break;
                    }
                }
            }
            if first > sent_next {
                if sent_next == 0 {
                    // Measure the loaded link before adding optional traffic.
                    link.large_repeat.resume_at = link
                        .large_repeat
                        .resume_at
                        .max(now_ms.saturating_add(REFRESH_HOLD_MS));
                }
                link.flights.push_back((first, now_ms));
                link.sent_next = first;
            }
            link.last_sent = Some((now_ms, view.sealed));
            link.last_ack_sent = header.ack;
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
            payload.extend_from_slice(&view.behind.to_le_bytes());
            for position in 0..self.links.len() {
                if self.links[position].lost {
                    continue;
                }
                if let Ok(datagram) = self.packet(position, SILENCE_KIND, &payload) {
                    output.push(datagram);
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
        let end = 1 + count * SILENCE_ENTRY;
        let behind = read_u32(payload, end)?;
        if payload.len() != end + 4
            || behind & !link.sources != 0
            || payload[1..end]
                .chunks_exact(SILENCE_ENTRY)
                .any(|entry| entry[0] >= MAX_PEERS || link.sources & (1 << entry[0]) == 0)
        {
            return Err(RelayError::Malformed);
        }
        for entry in payload[1..end].chunks_exact(SILENCE_ENTRY) {
            let source = &mut ordering.sources[usize::from(entry[0])];
            let heard = now_ms.saturating_sub(u64::from(read_u32(entry, 1)?));
            source.heard_ms = source.heard_ms.max(heard);
        }
        link.reports_silence = true;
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
        received_at: Option<u64>,
    ) -> Result<(), RelayError> {
        let mut ordering = ordering;
        self.apply_frame(position, payload, ordering.as_deref_mut(), received_at)?;
        if let Some(ordering) = ordering {
            // A late original, timeout repair or parity may bridge several
            // gaps. Never replay ACKs, timing samples or liveness.
            loop {
                let link = &mut self.links[position];
                let Some(entry) = link.pending_frames.first_entry() else {
                    break;
                };
                if *entry.key() > link.inbox_next {
                    break;
                }
                let cached = entry.remove();
                self.apply_frame(position, &cached.body, Some(ordering), None)?;
            }
        }
        Ok(())
    }

    fn apply_frame(
        &mut self,
        position: usize,
        payload: &[u8],
        ordering: Option<&mut OrderingRoom>,
        received_at: Option<u64>,
    ) -> Result<(), RelayError> {
        let header = Header::read(payload, self.adjudicated)?;
        let first = header.first;
        let sealed = header.sealed;
        let sources = self.links[position].sources;
        let from_coordinator = self.links[position].index == 0;
        // Validate and restore the whole batch before acknowledging anything.
        // Keep payload itself in wire form for the bounded reorder cache.
        let entries = frame::read_entries(
            Reader(&payload[header.len()..]),
            header.count,
            sources,
            from_coordinator,
        )?;
        let end = first
            .checked_add(entries.len() as u64)
            .ok_or(RelayError::Malformed)?;
        let next = self.links[position].inbox_next;
        let fresh = next.saturating_sub(first).min(entries.len() as u64) as usize;
        if ordering.as_ref().is_some_and(|room| {
            entries
                .iter()
                .skip(fresh)
                .any(|entry| entry.frame <= room.head)
        }) {
            return Err(RelayError::Malformed);
        }
        let link = &mut self.links[position];
        if let Some(now_ms) = received_at {
            let previous_ack = link.receipts.next;
            link.receipts
                .acknowledge(header.ack, header.sack, link.sent_next)?;
            let flags = header.flags;
            link.cancelled |= flags & CANCEL_START != 0;
            if flags & MATCH_STARTED != 0 {
                link.heard_started = Some(now_ms);
                self.peer_failed |= flags & MATCH_FAILED != 0;
            }
            let sent_ms = header.sent;
            let echo_ms = header.echo;
            if let Some(setup) = header.setup
                && link.echo.is_none_or(|(sent, _)| sent_ms >= sent)
            {
                link.ready = setup.ready & sources;
                link.agreement = setup.agreement;
                if link.index == 0 {
                    link.start_at = setup.start_at;
                }
            }
            let mut unstable = false;
            if echo_ms != 0 && echo_ms <= now_ms {
                link.echoed_ms = link.echoed_ms.max(echo_ms);
                let hold = u64::from(header.hold);
                let rtt = (now_ms - echo_ms).saturating_sub(hold);
                if let Some((best, _)) = link.best_sample() {
                    let rise = rtt.saturating_sub(best);
                    unstable = rise > RTT_EXCURSION_MS;
                    // RTT covers both directions. Require an outstanding
                    // flight at least a round trip old and no ACK progress.
                    if rise >= HISTORY_RTT_RISE_MS
                        && link.receipts.next == previous_ack
                        && link.flights.front().is_some_and(|&(end, at)| {
                            end > previous_ack && now_ms.saturating_sub(at) >= best
                        })
                    {
                        link.limit_history(now_ms, best);
                    }
                    if rise > HISTORY_RTT_RISE_MS {
                        link.large_repeat.resume_at = now_ms.saturating_add(LARGE_REPEAT_HOLD_MS);
                    }
                }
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
                // Ignore the latest four sequence slots to allow reordering.
                // Keep refresh active on persistently lossy connections even
                // when the extra packets are hiding gaps in the seal stream.
                let missing =
                    link.received.maximum >= 36 && (link.received.seen >> 4) as u32 != u32::MAX;
                if sealed != 0 && missing {
                    link.large_repeat.loss_until = now_ms.saturating_add(LARGE_REPEAT_HOLD_MS);
                }
                if sealed != 0
                    && (missing
                        || unstable
                        || link.echo.is_some_and(|(last, _)| {
                            sent_ms - last > IDLE_INTERVAL_MS + GAP_REORDER_MS
                        }))
                {
                    link.request_until = now_ms.saturating_add(REFRESH_HOLD_MS);
                }
                link.refresh = flags & REQUEST_REFRESH != 0;
                link.echo = Some((sent_ms, now_ms));
            }
        }
        let Some(ordering) = ordering else {
            return Ok(());
        };
        if first > link.inbox_next {
            link.remember(first, end, sealed, payload);
            // Echo this later FRAME with the unchanged ACK on the next pass.
            // Further packets beyond the same hole keep the normal cadence.
            if link.reported_gap != Some(link.inbox_next) {
                link.reported_gap = Some(link.inbox_next);
                link.last_sent = None;
            }
            return Ok(());
        }
        // A finished room already has every entry it will archive.
        if ordering.finished_at.is_none() {
            for entry in entries.into_iter().skip(fresh) {
                ordering.accept_remote(entry.frame, entry.source, entry.batch, &entry.data);
            }
        }
        link.inbox_next = link.inbox_next.max(end);
        link.sealed = link.sealed.max(sealed);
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
                federation.receive_frame(
                    position,
                    payload,
                    room.ordering.as_mut(),
                    Some(now_ms),
                )?;
                #[cfg(feature = "federation-fec")]
                federation.accept_fec(
                    position,
                    read_u64(bytes, 21)?,
                    kind,
                    payload,
                    room.ordering.as_mut(),
                )?;
                // Only the coordinator's cancel binds; it honours any request.
                if payload[0] & CANCEL_START != 0
                    && room.ordering.is_none()
                    && (federation.own == 0 || federation.links[position].index == 0)
                {
                    self.closed_startups.close(id, now);
                }
                self.advance_ordering_room(id, now_ms);
                Ok(Vec::new())
            }
            #[cfg(feature = "federation-fec")]
            fec::KIND => {
                federation.accept_fec(
                    position,
                    read_u64(bytes, 21)?,
                    kind,
                    payload,
                    room.ordering.as_mut(),
                )?;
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
            // Leave room for a full pass of originals, including pace,
            // checksums and silence, before spending any unreserved bytes.
            let full_pass =
                federation.links.len() * (LINK_PACKETS * LINK_COPIES + 3) * MAX_DATAGRAM;
            let allow_extra_history = self.outgoing.permits(
                now,
                self.outgoing.reserved + full_pass as u64,
                TOTAL_BYTES_PER_SECOND,
            );
            #[cfg(feature = "federation-fec")]
            let allow_extra_history =
                allow_extra_history && self.federation_fec == FederationFec::Off;
            let view = match room.ordering.as_mut() {
                Some(ordering) => LinkView {
                    allow_extra_history,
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
                    allow_extra_history: false,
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
            let datagrams = federation.frames(&view, now_ms);
            let cost = datagrams
                .iter()
                .map(|datagram| datagram.bytes.len() as u64)
                .sum();
            if self
                .outgoing
                .admit_part(&mut room.outgoing, now, cost, TOTAL_BYTES_PER_SECOND)
            {
                self.outgoing.charge_part(&mut room.outgoing, cost);
                // Admit the original flight first. A repair can spend only
                // remaining bandwidth and must never displace this flight.
                #[cfg(feature = "federation-fec")]
                let repairs = if self.federation_fec != FederationFec::Off && view.sealed != 0 {
                    federation.repairs(self.federation_fec, now_ms, &datagrams)
                } else {
                    Vec::new()
                };
                output.extend(datagrams);
                #[cfg(feature = "federation-fec")]
                for repair in repairs {
                    let bytes = repair.bytes.len() as u64;
                    if self.outgoing.admit_part(
                        &mut room.outgoing,
                        now,
                        bytes,
                        TOTAL_BYTES_PER_SECOND,
                    ) {
                        self.outgoing.charge_part(&mut room.outgoing, bytes);
                        output.push(repair);
                    }
                }
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    mod compression;
    mod long_haul;
    #[cfg(feature = "wan-compare")]
    mod wan;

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
        command: &'static [u8],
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

        /// These entries cannot ride a bare seal. Exercise the feedback and
        /// timeout paths independently of long-link piggybacking.
        fn large_batches() -> Self {
            Self {
                command: &[7; ORDERING_BATCH_CAPACITY],
                ..Self::new(false)
            }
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
                command: b"move",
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
                    let carries =
                        datagram.bytes[29] == FRAME_KIND && datagram.bytes[LINK_HEADER + 1] != 0;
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
            self.step_with(|_, _, _| true);
        }

        fn step_with(&mut self, mut deliver: impl FnMut(usize, u64, &[u8]) -> bool) {
            self.now += 1;
            for relay in 0..2 {
                let clock = self.clock(relay);
                self.relays[relay].advance_clock(clock, unix(clock));
                let mut datagrams = self.relays[relay].drain_federation(clock, unix(clock));
                datagrams.retain(|packet| deliver(relay, self.now, &packet.bytes));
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

        fn submit(&mut self, relay: usize, batch_id: u64) -> u32 {
            let clock = self.clock(relay);
            let mut bytes = Vec::new();
            self.clients[relay]
                .test_submit(batch_id, self.command, &mut bytes)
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
            if self.clients[relay]
                .ordering
                .as_ref()
                .is_some_and(|ordering| ordering.leave.is_some())
            {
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
            let frames = [self.submit(0, 1), self.submit(1, 1)];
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

    #[cfg(feature = "federation-fec")]
    #[test]
    fn parity_recovers_a_missing_large_batch_before_a_round_trip() {
        let run = |mode| {
            let mut game = Match::new(false);
            game.command = &[3; 240];
            game.link_delay_ms = [110; 2];
            for server in &mut game.relays {
                server.set_federation_fec(mode);
            }
            game.lose = LINK_COPIES;
            while game.ordering(0).sealed < 10 || game.ordering(1).sealed < 10 {
                game.step();
            }
            let frame = game.submit(0, 1);
            game.submit(1, 1);
            let submitted = game.now;
            while game.ordering(1).head < frame {
                assert!(game.now < submitted + 1000);
                game.step();
            }
            let waited = game.now - game.carried[0][0];
            for _ in 0..500 {
                game.step();
            }
            let stream = game.stream(0);
            assert_eq!(stream, game.stream(1));
            let commands: Vec<_> = stream.iter().filter_map(|(.., entry)| *entry).collect();
            assert_eq!(commands, [(0, 1), (1, 1)]);
            let state = &game.relays[1].rooms[&[5; 16]]
                .federation
                .as_ref()
                .unwrap()
                .links[0]
                .fec;
            if mode != FederationFec::Off {
                assert!(state.as_ref().unwrap().useful > 0);
            }
            waited
        };
        assert!(run(FederationFec::Off) > 220);
        assert_eq!(run(FederationFec::Large), 110 + LINK_INTERVAL_MS);
    }

    #[test]
    fn a_later_seal_exposes_a_lost_pair_before_the_retry_timeout() {
        let mut game = Match::large_batches();
        let healthy = game.play();
        for _ in 0..500 {
            game.step();
        }
        assert_eq!(
            game.carried.map(|sent| sent.len()),
            [LINK_COPIES; 2],
            "one command each way"
        );
        // Both copies of A's command are lost. B promptly echoes the next
        // bare seal without acknowledging the missing command.
        let mut game = Match::large_batches();
        game.lose = LINK_COPIES;
        let latency = game.play();
        for _ in 0..500 {
            game.step();
        }
        let sent = &game.carried[0];
        assert_eq!(sent.len(), 2 * LINK_COPIES);
        let retry = sent[LINK_COPIES] - sent[0];
        // One pass to echo the gap and one to send the repair.
        assert_eq!(retry, FAST_INTERVAL_MS + 2 * LINK_MS + 2);
        assert!(retry < 2 * LINK_MS + RESEND_MARGIN_MS);
        assert_eq!(latency[0], healthy[0]);
        assert_eq!(latency[1], healthy[1] + retry);
        let stream = game.stream(0);
        assert_eq!(stream, game.stream(1));
        let commands: Vec<_> = stream.iter().filter_map(|(.., entry)| *entry).collect();
        assert_eq!(commands, [(0, 1), (1, 1)]);
    }

    #[test]
    fn a_lost_gap_repair_waits_for_the_normal_timeout() {
        let mut game = Match::large_batches();
        game.lose = 2 * LINK_COPIES;
        game.play();
        for _ in 0..500 {
            game.step();
        }
        let sent = &game.carried[0];
        assert_eq!(sent.len(), 3 * LINK_COPIES);
        let overdue = 2 * LINK_MS + RESEND_MARGIN_MS;
        assert!(sent[LINK_COPIES] - sent[0] < overdue);
        assert_eq!(sent[2 * LINK_COPIES] - sent[LINK_COPIES], overdue);
        assert_eq!(game.stream(0), game.stream(1));
    }

    #[test]
    fn a_link_without_feedback_still_retries_on_timeout() {
        let mut game = Match::large_batches();
        while game.ordering(0).sealed < 10 {
            game.step();
        }
        game.submit(0, 1);
        for _ in 0..500 {
            game.step();
            // No subsequent FRAME reaches B to expose A's missing entries.
            game.links.retain(|(_, to, _)| *to != 1);
        }
        let sent = &game.carried[0];
        assert_eq!(sent.len(), 2 * LINK_COPIES);
        assert_eq!(sent[LINK_COPIES] - sent[0], 2 * LINK_MS + RESEND_MARGIN_MS);
    }

    #[test]
    fn late_originals_do_not_reorder_the_stream_or_disable_the_next_repair() {
        // The second batch is still in flight. Repair only the missing
        // flight, even when both could fit in one datagram.
        check_late_originals(&[7; PIGGYBACK_BYTES + 1 - ENTRY_HEADER]);
        check_late_originals(&[7; ORDERING_BATCH_CAPACITY]);
    }

    fn check_late_originals(command: &'static [u8]) {
        let mut game = Match::new(false);
        game.command = command;
        while game.ordering(0).sealed < 10 {
            game.step();
        }
        // Both originals arrive after their repair. The next batch crosses
        // on time but must wait for the missing prefix.
        game.link_delay_ms[0] = LINK_MS + 300;
        let first = game.submit(0, 1);
        while game.ordering(0).sealed < first {
            game.step();
        }
        game.link_delay_ms[0] = LINK_MS;
        let second = game.submit(0, 2);
        for _ in 0..600 {
            game.step();
        }
        let sent = &game.carried[0];
        let end = 3 * LINK_COPIES;
        assert_eq!(sent.len(), end);
        assert_eq!(sent[2 * LINK_COPIES], sent[end - 1], "one repair pass");
        assert!(sent[2 * LINK_COPIES] - sent[0] < 2 * LINK_MS + RESEND_MARGIN_MS);

        // Once the first two batches are acknowledged a new gap can trigger
        // its own early repair.
        game.lose = LINK_COPIES;
        let third = game.submit(0, 3);
        for _ in 0..600 {
            game.step();
        }
        let sent = &game.carried[0][end..];
        assert_eq!(sent.len(), 2 * LINK_COPIES);
        assert!(sent[LINK_COPIES] - sent[0] < 2 * LINK_MS + RESEND_MARGIN_MS);
        let stream = game.stream(0);
        assert_eq!(stream, game.stream(1));
        let commands: Vec<_> = stream
            .into_iter()
            .filter_map(|(_, frame, entry)| Some((frame, entry?)))
            .collect();
        assert_eq!(
            commands,
            [(first, (0, 1)), (second, (0, 2)), (third, (0, 3))]
        );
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
            ([true; 2], b'1'),
            ([true; 2], b'2'),
            ([true; 2], b'5'),
            ([true; 2], b'6'),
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
