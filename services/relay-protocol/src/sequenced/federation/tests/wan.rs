//! A/B on the inter-relay hop only. Production command admission, federation
//! clocks, seals, merge and journals, with the relay_netsim virtual network.
//! Compare Vera with VeraNoLargeRepeat for the effect of scheduled large
//! repeats, or VeraRepeat for a separate delayed datagram. WAN_SCENARIOS
//! takes a comma-separated selection (e.g. busy,mixed,busycut). The limit*
//! cases serialize the two directions separately and require WAN_PAIRED=0.
//! orders3 and orders5 exercise command compression with 3% and 5% loss.
//! busy retains fixed-size opaque input as a transport-only control.
mod arq;
mod quic;

use super::*;
use crate::netsim::{
    network::{Link as Path, Rng},
    report::IP_UDP_BYTES,
    scenario::LinkSpec,
};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

const START: u64 = 5000;
const SETUP: u64 = 2000;
const LENGTH: u64 = 60_000;
const ROOM_ID: [u8; 16] = [5; 16];

#[derive(Clone, Copy, Debug, Serialize)]
enum Mode {
    Vera,
    VeraNoLargeRepeat,
    Vera25,
    Vera50,
    Vera75,
    Vera100,
    VeraFec,
    VeraSpaced,
    VeraLarge,
    VeraRepeat,
    VeraPairCopy,
    Kcp,
    KcpFec,
    QuicStream,
    QuicDatagram,
    QuicSplit,
    QuicMixed,
    KcpMixed,
    KcpFecMixed,
}

impl Mode {
    fn reliable(self) -> bool {
        matches!(
            self,
            Self::Kcp
                | Self::KcpFec
                | Self::KcpMixed
                | Self::KcpFecMixed
                | Self::QuicStream
                | Self::QuicMixed
        )
    }
}

// For mixed transports, reliable delivery is needed only for new entries.
// Later seals supersede bare seals and the periodic reports refresh themselves.
fn carries_entries(data: &[u8]) -> bool {
    data[29] == FRAME_KIND && data[LINK_HEADER + 1] > 0
}

#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
enum BatchSize {
    Fixed(usize),
    Cycle(&'static [usize]),
    Orders { actors: usize },
}

#[derive(Clone, Copy, Serialize)]
struct Scenario {
    name: &'static str,
    delay: [u64; 2],
    jitter: u64,
    loss: f64,
    blackout: u64,
    apm: u64,
    size: BatchSize,
    #[serde(skip_serializing_if = "Option::is_none")]
    bandwidth_kbps: Option<u64>,
}

const NORMAL: Scenario = Scenario {
    name: "clean220",
    delay: [110, 110],
    jitter: 0,
    loss: 0.,
    blackout: 0,
    apm: 120,
    size: BatchSize::Fixed(19),
    bandwidth_kbps: None,
};
// Synthetic batch. An uncached run of 44 matching MegaMission orders
// would also encode to 25 + 43 * 5 bytes.
const BUSY: Scenario = Scenario {
    name: "busy",
    jitter: 15,
    loss: 0.03,
    size: BatchSize::Fixed(240),
    apm: 300,
    ..NORMAL
};
const CASES: [Scenario; 8] = [
    NORMAL,
    Scenario {
        name: "near160",
        delay: [80, 80],
        jitter: 5,
        loss: 0.005,
        ..NORMAL
    },
    Scenario {
        name: "random1",
        jitter: 15,
        loss: 0.01,
        ..NORMAL
    },
    Scenario {
        name: "random5",
        jitter: 15,
        loss: 0.05,
        ..NORMAL
    },
    Scenario {
        name: "asymmetric",
        delay: [95, 145],
        jitter: 25,
        loss: 0.03,
        ..NORMAL
    },
    Scenario {
        name: "cut35",
        jitter: 15,
        blackout: 35,
        ..NORMAL
    },
    Scenario {
        name: "cut85",
        jitter: 15,
        blackout: 85,
        ..NORMAL
    },
    BUSY,
];

// Match BUSY's original 240 B with actual 44-actor command layouts.
const ORDERS: Scenario = Scenario {
    name: "orders3",
    size: BatchSize::Orders { actors: 44 },
    ..BUSY
};

// Opt in by name through WAN_SCENARIOS. A serialized link needs one
// continuous queue per direction, so the rate-limited cases run unpaired.
const EXTRA_CASES: [Scenario; 9] = [
    Scenario {
        name: "busyjit",
        loss: 0.,
        ..BUSY
    },
    Scenario {
        name: "busycut",
        loss: 0.,
        blackout: 85,
        ..BUSY
    },
    Scenario {
        name: "mixed",
        size: BatchSize::Cycle(&[25, 70, 25, 140, 25, 70, 240, 25, 510, 25]),
        ..BUSY
    },
    Scenario {
        name: "limit64",
        bandwidth_kbps: Some(64),
        ..BUSY
    },
    Scenario {
        name: "limit96",
        bandwidth_kbps: Some(96),
        ..BUSY
    },
    Scenario {
        name: "limit128",
        bandwidth_kbps: Some(128),
        ..BUSY
    },
    Scenario {
        name: "limit256",
        bandwidth_kbps: Some(256),
        ..BUSY
    },
    ORDERS,
    Scenario {
        name: "orders5",
        loss: 0.05,
        ..ORDERS
    },
];

// Reproduce both nearby and permuted IDs without consuming a single draw
// from the timing or loss streams. Alternate moves and attacks. Neither
// actor order nor the per-batch mix depends on the transport.
fn group_order(side: usize, id: u64, actors: usize) -> Vec<u8> {
    let mut state = id ^ ((side as u64 + 1) << 48);
    let mut next = 1000 + (id % 200) as u32 + side as u32 * 2000;
    let ids = (0..actors)
        .map(|i| {
            if (id / 2) % 2 == 0 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                next += 1 + (state >> 32) as u32 % 29;
                next
            } else {
                let y = (i as u32 + id as u32) % 8192;
                let y = ((y ^ (y >> 4)) * 3557) & 8191;
                let y = ((y ^ (y >> 6)) * 1999) & 8191;
                1000 + (y ^ (y >> 4))
            }
        })
        .collect::<Vec<_>>();
    let attack = id % 2 == 1;
    let target = if attack {
        15000 + id as u32
    } else {
        72064 + (id % 100) as u32
    };
    compression::mission(&ids, attack, target)
}

impl Scenario {
    fn batch(self, side: usize, id: u64) -> Vec<u8> {
        let len = match self.size {
            BatchSize::Orders { actors } => return group_order(side, id, actors),
            BatchSize::Fixed(len) => len,
            BatchSize::Cycle(sizes) => sizes[(id - 1) as usize % sizes.len()],
        };
        let mut data = vec![side as u8; len];
        data[..8].copy_from_slice(&id.to_le_bytes());
        data
    }

    fn spec(self, seed: u64, side: usize, active: bool) -> LinkSpec {
        let mut spec = LinkSpec {
            delay_ms: self.delay[side] as f64,
            ..Default::default()
        };
        if active {
            spec.jitter_ms = self.jitter as f64;
            spec.loss = self.loss;
            if let Some(rate) = self.bandwidth_kbps {
                spec.bandwidth_bps = rate * 1000;
                spec.queue_ms = 100.0;
            }
            if self.blackout > 0 {
                // Outages on the same timeline for every protocol, independent
                // of both the number of packets and the command schedule.
                let mut rng = Rng::new(seed, 30 + side as u64);
                for t in (START..START + LENGTH).step_by(1000) {
                    let at = t + rng.next_u64() % 900;
                    spec.outages.push([at, at + self.blackout]);
                }
            }
        }
        spec
    }

    fn path(self, seed: u64, side: usize, active: bool) -> Path {
        Path::new(
            self.spec(seed, side, active),
            Rng::new(seed, 10 + side as u64),
        )
    }
}

// Sensitivity check for native modes only. The original, control and
// redundant packets draw from separate streams per direction and seal.
// Thus adding parity cannot shift later seals' random loss or jitter.
// Blackouts still depend on the actual transmission time.
struct Matched {
    spec: LinkSpec,
    seed: u64,
    side: usize,
    streams: [Option<(u32, Path)>; 3],
}

impl Matched {
    fn new(s: Scenario, seed: u64, side: usize) -> Self {
        let spec = s.spec(seed, side, true);
        assert!(spec.burst.is_none() && spec.bandwidth_bps == 0);
        Self {
            spec,
            seed,
            side,
            streams: Default::default(),
        }
    }

    fn path(&mut self, seal: u32, kind: u8, extra: bool) -> &mut Path {
        let group = if extra {
            2
        } else {
            usize::from(kind != FRAME_KIND)
        };
        let slot = &mut self.streams[group];
        if slot.as_ref().is_none_or(|(last, _)| *last != seal) {
            let stream = 100 + u64::from(seal) * 6 + (self.side * 3 + group) as u64;
            *slot = Some((
                seal,
                Path::new(self.spec.clone(), Rng::new(self.seed, stream)),
            ));
        }
        &mut slot.as_mut().unwrap().1
    }
}

#[derive(Default, Serialize)]
struct Stats {
    // All times are milliseconds, indexed by issuing relay / advancing relay.
    own: [Vec<u64>; 2],
    both: [Vec<u64>; 2],
    gaps: [Vec<u64>; 2],
    bytes: [usize; 2],
    packets: [usize; 2],
    lost: [usize; 2],
    fec_recovered: usize,
    fec_advanced: usize,
    extra_packets: usize,
    extra_bytes: usize,
    backpressure: usize,
}

struct Order {
    side: usize,
    id: u64,
    at: u64,
    frame: u32,
    data: Vec<u8>,
}
fn submit(
    game: &mut Match,
    orders: &mut Vec<Order>,
    side: usize,
    id: u64,
    at: u64,
    data: Vec<u8>,
) -> bool {
    let mut raw = Vec::new();
    let clock = game.clock(side);
    game.clients[side].test_submit(id, &data, &mut raw).unwrap();
    let ack = events(&mut game.relays[side], &mut game.clients[side], &raw, clock);
    let frame = match ack[0] {
        OrderEvent::Ack { frame, .. } => frame,
        OrderEvent::Error {
            code: OrderError::Backpressure,
            ..
        } => return false,
        _ => panic!("failed to submit: {:?}", ack[0]),
    };
    orders.push(Order {
        side,
        id,
        at,
        frame,
        data,
    });
    true
}

type Wire = Vec<Vec<u8>>;

fn simulate(s: Scenario, seed: u64, mode: Mode, paired: bool) -> Stats {
    let mut game = Match::new(false);
    for server in &mut game.relays {
        server.set_federation_fec(match mode {
            Mode::VeraFec | Mode::VeraPairCopy => FederationFec::Pair,
            Mode::VeraSpaced => FederationFec::Spaced,
            Mode::VeraLarge => FederationFec::Large,
            _ => FederationFec::Off,
        });
    }
    let mut duplicates: [VecDeque<(u64, Vec<u8>)>; 2] = Default::default();
    let mut recent: [VecDeque<Vec<u8>>; 2] = Default::default();
    let mut matched = paired.then(|| [0, 1].map(|i| Matched::new(s, seed, i)));
    let mut arq = matches!(
        mode,
        Mode::Kcp | Mode::KcpFec | Mode::KcpMixed | Mode::KcpFecMixed
    )
    .then(|| [(); 2].map(|_| arq::Arq::new(matches!(mode, Mode::KcpFec | Mode::KcpFecMixed))));
    let mut quic = matches!(
        mode,
        Mode::QuicStream | Mode::QuicDatagram | Mode::QuicSplit | Mode::QuicMixed
    )
    .then(|| quic::Quic::pair(mode));
    let mut paths = [0, 1].map(|i| s.path(seed, i, false));
    let mut network: BTreeMap<u64, [Wire; 2]> = BTreeMap::new();
    let mut stats = Stats::default();
    let mut content = [0, 1].map(|i| Rng::new(seed, 20 + i));
    let period = 60_000.0 / s.apm as f64;
    let mut next = [0, 1].map(|i| START as f64 + content[i].exponential(period));
    let mut ids = [0; 2];
    let mut pending = [VecDeque::new(), VecDeque::new()];
    let mut retry_at = [0; 2];
    let mut orders = vec![];
    let mut arrivals: [Vec<u64>; 2] = Default::default();
    let mut last = [0; 2];
    for ms in 0..START + LENGTH + 3000 {
        if ms == START {
            paths = [0, 1].map(|i| s.path(seed, i, true));
        }
        let measured = (START..START + LENGTH).contains(&ms);
        let mut input = network.remove(&ms).unwrap_or_default();
        let mut inbox: [Wire; 2] = Default::default();
        if ms >= SETUP {
            game.now = ms - SETUP;
            if measured {
                for side in 0..2 {
                    while next[side] <= ms as f64 {
                        ids[side] += 1;
                        pending[side].push_back((ids[side], ms));
                        next[side] += content[side].exponential(period);
                    }
                }
            }
            // Same local retry rule for every stack, charging the queueing
            // delay to the original input time, never losing an order.
            for side in 0..2 {
                while let Some(&(id, at)) = pending[side].front() {
                    if ms < retry_at[side] {
                        break;
                    }
                    if !submit(&mut game, &mut orders, side, id, at, s.batch(side, id)) {
                        stats.backpressure += 1;
                        retry_at[side] = ms + 16;
                        break;
                    }
                    pending[side].pop_front();
                }
            }
        }
        for i in 0..2 {
            let mut messages = Wire::new();
            if ms >= SETUP {
                let t = game.clock(i);
                let relay = &mut game.relays[i];
                relay.advance_clock(t, unix(t));
                // Keep the original controls independent. In particular,
                // VeraRepeat adds a separate delayed copy on the wire.
                if !matches!(mode, Mode::Vera) {
                    let room = relay.rooms.get_mut(&ROOM_ID).unwrap();
                    room.federation.as_mut().unwrap().links[0]
                        .large_repeat
                        .loss_until = 0;
                }
                let outgoing = relay.drain_federation(t, unix(t));
                for pkt in outgoing {
                    assert_eq!(pkt.endpoint, game.addresses[1 - i]);
                    // The production duplicate pair differs in sequence and tag.
                    if pkt.bytes[29] == FRAME_KIND
                        && messages.last().is_some_and(|prev| {
                            prev[29..prev.len() - MAC_LEN]
                                == pkt.bytes[29..pkt.bytes.len() - MAC_LEN]
                        })
                    {
                        if mode.reliable() {
                            continue;
                        }
                        // Isolate copy timing: defer just the twin on the wire,
                        // with no new packet or change to the original timestamp.
                        let delay = match mode {
                            Mode::Vera25 => 25,
                            Mode::Vera50 => 50,
                            Mode::Vera75 => 75,
                            Mode::Vera100 => 100,
                            _ => 0,
                        };
                        if delay != 0 {
                            duplicates[i].push_back((ms + delay, pkt.bytes));
                            continue;
                        }
                    }
                    messages.push(pkt.bytes);
                }
                while duplicates[i].front().is_some_and(|(due, _)| *due <= ms)
                    && !matches!(mode, Mode::VeraRepeat)
                {
                    messages.push(duplicates[i].pop_front().unwrap().1);
                }
                if mode.reliable() {
                    // KCP/STREAM own retries. Retain the application's log,
                    // cursors and ACKs but retire its retry/repeat timers.
                    relay
                        .rooms
                        .get_mut(&ROOM_ID)
                        .unwrap()
                        .federation
                        .as_mut()
                        .unwrap()
                        .links[0]
                        .flights
                        .clear();
                }
            }
            let mut outgoing = Wire::new();
            let mut input = std::mem::take(&mut input[i]);
            if let Some(q) = &mut quic {
                q[i].step(ms, input, messages, &mut inbox[i], &mut outgoing);
            } else if let Some(a) = &mut arq {
                let mixed = matches!(mode, Mode::KcpMixed | Mode::KcpFecMixed);
                if mixed {
                    input.retain_mut(|data| {
                        let raw = data.pop().unwrap() == 1;
                        if raw {
                            inbox[i].push(std::mem::take(data));
                        }
                        !raw
                    });
                    messages.retain_mut(|msg| {
                        if carries_entries(msg) {
                            return true;
                        }
                        msg.push(1);
                        outgoing.push(std::mem::take(msg));
                        false
                    });
                }
                let before = outgoing.len();
                a[i].step(ms, input, messages, &mut inbox[i], &mut outgoing);
                if mixed {
                    for pkt in &mut outgoing[before..] {
                        pkt.push(0);
                    }
                }
            } else {
                inbox[i] = input;
                outgoing = messages;
            }
            let originals = outgoing.len();
            if matches!(mode, Mode::VeraRepeat) {
                // One delayed copy for the same large flights as Large.
                // Keep the original sequence so late copies are ordinary replays.
                let mut last = None;
                for packet in &outgoing {
                    if carries_entries(packet)
                        && frame::over_repeat_budget(&packet[LINK_HEADER..packet.len() - MAC_LEN])
                        && packet.len() <= MAX_DATAGRAM - 20
                    {
                        let body = &packet[LINK_HEADER..packet.len() - MAC_LEN];
                        if last != Some(body) {
                            duplicates[i].push_back((ms + LINK_INTERVAL_MS, packet.clone()));
                            last = Some(body);
                        }
                    }
                }
                while duplicates[i].front().is_some_and(|(due, _)| *due <= ms) {
                    outgoing.push(duplicates[i].pop_front().unwrap().1);
                }
            }
            for (index, mut packet) in outgoing.into_iter().enumerate() {
                let extra = index >= originals
                    || (matches!(
                        mode,
                        Mode::VeraFec | Mode::VeraSpaced | Mode::VeraLarge | Mode::VeraPairCopy
                    ) && packet[29] == fec::KIND);
                if matches!(mode, Mode::VeraPairCopy) {
                    // Same pair selection and send time as Pair. Replace the
                    // parity on the wire with a copy of the earlier original.
                    if extra {
                        let first = read_u64(&packet, LINK_HEADER).unwrap();
                        packet = recent[i]
                            .iter()
                            .find(|p| read_u64(p, 21).unwrap() == first)
                            .unwrap()
                            .clone();
                    } else if packet[29] == FRAME_KIND {
                        if recent[i].len() == 128 {
                            recent[i].pop_front();
                        }
                        recent[i].push_back(packet.clone());
                    }
                }
                let bytes = packet.len() + IP_UDP_BYTES;
                if measured {
                    if extra {
                        assert!(packet.len() <= MAX_DATAGRAM);
                        stats.extra_packets += 1;
                        stats.extra_bytes += bytes;
                    }
                    stats.packets[i] += 1;
                    stats.bytes[i] += bytes;
                }
                let path = if let Some(streams) = &mut matched
                    && ms >= START
                {
                    streams[i].path(game.ordering(i).sealed, packet[29], extra)
                } else {
                    &mut paths[i]
                };
                match path.transmit(ms * 1000, bytes) {
                    Ok(times) => {
                        assert_eq!(times.len(), 1);
                        let due = times[0].div_ceil(1000);
                        network.entry(due).or_default()[1 - i].push(packet);
                    }
                    Err(_) if measured => stats.lost[i] += 1,
                    Err(_) => {}
                }
            }
        }
        if ms < SETUP {
            continue;
        }
        for i in 0..2 {
            let t = game.clock(i);
            for packet in inbox[i].drain(..) {
                let result = game.relays[i].process_at(game.addresses[1 - i], &packet, unix(t), t);
                if matches!(mode, Mode::VeraRepeat | Mode::VeraPairCopy)
                    && matches!(result, Err(RelayError::Replay))
                {
                    continue;
                }
                let forwarded = result.unwrap();
                assert!(forwarded.is_empty());
            }
            let head = game.ordering(i).head as usize;
            if head > arrivals[i].len() {
                if measured {
                    stats.gaps[i].push(ms - last[i]);
                }
                last[i] = ms;
                arrivals[i].resize(head, ms);
            }
        }
    }
    // Require both journal streams to contain every submitted batch, once,
    // with the same frame and payload. The last empty turns can be in flight.
    for relay in &game.relays {
        if let Some(state) = &relay.rooms[&ROOM_ID].federation.as_ref().unwrap().links[0].fec {
            stats.fec_recovered += state.restored;
            stats.fec_advanced += state.useful;
        }
    }
    let [a, b] = game.relays.each_mut().map(|relay| {
        relay
            .rooms
            .get_mut(&ROOM_ID)
            .unwrap()
            .ordering
            .as_mut()
            .unwrap()
            .full_history()
    });
    let common = a.len().min(b.len());
    assert_eq!(a[..common], b[..common]);
    let mut expected = BTreeMap::new();
    for order in orders {
        let Order {
            side,
            id,
            at,
            frame,
            data,
        } = order;
        let f = frame as usize - 1;
        let own = arrivals[side][f];
        stats.own[side].push(own - at);
        stats.both[side].push(own.max(arrivals[1 - side][f]) - at);
        assert!(expected.insert((side as u8, id), (frame, data)).is_none());
    }
    for record in &a[..common] {
        if record[0] == BATCH_EVENT {
            let (f, bytes) = expected
                .remove(&(record[13], read_u64(record, 14).unwrap()))
                .unwrap();
            assert_eq!(f, read_u32(record, 9).unwrap());
            assert_eq!(bytes, record[22..]);
        }
    }
    assert!(expected.is_empty());
    assert!(pending.iter().all(VecDeque::is_empty));
    for (side, n) in ids.into_iter().enumerate() {
        assert_eq!(stats.own[side].len() as u64, n);
    }
    for journal in [&a, &b] {
        assert_eq!(
            journal.iter().filter(|r| r[0] == BATCH_EVENT).count() as u64,
            ids.iter().sum::<u64>()
        );
    }
    assert!(stats.gaps.iter().all(|g| g.len() > 100));
    if let Some(arq) = arq {
        stats.fec_recovered = arq.iter().map(arq::Arq::recovered).sum();
    }
    stats
}

#[test]
fn paired_loss_keeps_seals_moving_when_only_one_relay_requests_refresh() {
    let scenario = CASES.into_iter().find(|s| s.name == "random5").unwrap();
    // Consecutive lost seals previously stalled A for 278 ms and B for
    // 203 ms. The two seeds exercise opposite directions of the same link.
    for (seed, side) in [(34, 0), (249, 1)] {
        let stats = simulate(scenario, seed, Mode::Vera, true);
        let worst = stats.gaps[side].iter().copied().max().unwrap();
        assert!(worst < 200, "seed {seed}, relay {side}: {worst} ms");
    }
}

#[test]
fn compact_orders_keep_the_prefix_when_both_originals_are_lost() {
    // At 32,345 ms both copies of entries 138 and 139 are lost. Classifying
    // them by wire length alone repeated only 139 and left a 338 ms gap.
    let stats = simulate(ORDERS, 5, Mode::Vera, true);
    assert!(stats.gaps[1].iter().all(|&gap| gap < 200));
    assert_eq!(stats.backpressure, 0);
    let baseline = simulate(BUSY, 5, Mode::Vera, true);
    assert!(stats.bytes.iter().sum::<usize>() * 4 < baseline.bytes.iter().sum::<usize>() * 3);
}

#[test]
fn a_large_batch_lost_twice_rides_the_next_scheduled_refresh() {
    // Busy seed 16 lost both originals of B's 44th batch. The previous
    // implementation needed a gap report and took 421 ms to merge it.
    let stats = simulate(BUSY, 16, Mode::Vera, true);
    assert!(stats.both[1][43] < 200);
    assert_eq!(stats.backpressure, 0);
}

#[test]
#[ignore = "offline inter-relay experiment; set WAN_OUT to a fresh directory"]
fn compare() {
    let dir = std::path::PathBuf::from(std::env::var("WAN_OUT").expect("WAN_OUT"));
    std::fs::create_dir_all(&dir).unwrap();
    let n = std::env::var("WAN_SEEDS")
        .unwrap_or("5".into())
        .parse::<u64>()
        .unwrap();
    let mode_filter = std::env::var("WAN_MODES").unwrap_or_default();
    let scenarios = std::env::var("WAN_SCENARIOS").unwrap_or_default();
    let paired = std::env::var("WAN_PAIRED").as_deref() == Ok("1");
    let mut jobs = VecDeque::new();
    for mode in [
        Mode::Vera,
        Mode::VeraNoLargeRepeat,
        Mode::Vera25,
        Mode::Vera50,
        Mode::Vera75,
        Mode::Vera100,
        Mode::VeraFec,
        Mode::VeraSpaced,
        Mode::VeraLarge,
        Mode::VeraRepeat,
        Mode::VeraPairCopy,
        Mode::Kcp,
        Mode::KcpFec,
        Mode::QuicStream,
        Mode::QuicDatagram,
        Mode::QuicSplit,
        Mode::QuicMixed,
        Mode::KcpMixed,
        Mode::KcpFecMixed,
    ] {
        if !mode_filter.is_empty() && !mode_filter.split(',').any(|p| p == format!("{mode:?}")) {
            continue;
        }
        if paired
            && !matches!(
                mode,
                Mode::Vera
                    | Mode::VeraNoLargeRepeat
                    | Mode::Vera25
                    | Mode::Vera50
                    | Mode::Vera75
                    | Mode::Vera100
                    | Mode::VeraFec
                    | Mode::VeraSpaced
                    | Mode::VeraLarge
                    | Mode::VeraRepeat
                    | Mode::VeraPairCopy
            )
        {
            continue;
        }
        let extra = EXTRA_CASES.into_iter().filter(|_| !scenarios.is_empty());
        for s in CASES.into_iter().chain(extra) {
            if scenarios.is_empty() {
                if paired && !matches!(s.name, "busy" | "cut85" | "random5") {
                    continue;
                }
            } else if !scenarios.split(',').any(|name| s.name == name) {
                continue;
            }
            assert!(
                !paired || s.bandwidth_kbps.is_none(),
                "use WAN_PAIRED=0 for queues"
            );
            for seed in 1..=n {
                jobs.push_back((mode, s, seed));
            }
        }
    }
    assert!(!jobs.is_empty());
    let queue = std::sync::Mutex::new(jobs);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let Some((mode, scenario, seed)) = queue.lock().unwrap().pop_front() else { break; };
                    let stats = simulate(scenario,seed,mode,paired);
                    let path = dir.join(format!("{mode:?}-{}-{seed}.json",scenario.name));
                    let r = serde_json::json!({"mode":mode,"scenario":scenario,"seed":seed,"stats":stats,"paired":paired});
                    std::fs::write(path,serde_json::to_vec(&r).unwrap()).unwrap();
                    eprintln!("checked {mode:?} {} {seed}",scenario.name);
                }
            });
        }
    });
}
