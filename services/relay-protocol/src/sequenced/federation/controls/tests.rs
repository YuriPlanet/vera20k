use super::*;
use crate::sequenced::tests::{
    TestDirectory, certificate, client, configure, connect, endpoint, events, pause_control, renew,
    speed_control, unix,
};

const ROOM: [u8; 16] = [5; 16];
const DELAY_MS: u64 = 88;
// Each relay's process clock runs this far ahead of the one before.
const CLOCK_STEP: u64 = 1000;

type Loses = dyn FnMut(usize, usize, &[u8]) -> bool;

/// One player on each of two or more linked relays: source `n` on relay `n`,
/// relay 0 the coordinator.
struct Linked {
    relays: Vec<RelayServer>,
    _journals: Vec<TestDirectory>,
    players: Vec<ClientSession>,
    addresses: Vec<SocketAddrV4>,
    wire: Vec<(u64, usize, usize, Vec<u8>)>,
    // Whether the link from one relay to another loses this packet.
    loses: Box<Loses>,
    // Up to this much more delay, another for each packet, so they overtake
    // each other.
    jitter: u64,
    seed: u32,
    // This much more delay on the last relay's links.
    far: u64,
    now: u64,
}

/// A pause status as the asker's game reads it.
#[derive(Debug, PartialEq, Eq)]
struct Told {
    supported: u32,
    id: u64,
    epoch: u64,
}

impl Linked {
    fn new(relays: usize) -> Self {
        Self::losing(relays, |_, _, _| false)
    }

    fn losing(count: usize, loses: impl FnMut(usize, usize, &[u8]) -> bool + 'static) -> Self {
        let keys: Vec<_> = (0..count)
            .map(|relay| SecretKey::new([11 + relay as u8; 32]))
            .collect();
        let addresses: Vec<_> = (0..count)
            .map(|relay| SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1 + relay as u8), 5000))
            .collect();
        let homes: Vec<_> = (0..count)
            .map(|relay| (addresses[relay], 1 << relay, &keys[relay]))
            .collect();
        let roster = sign_federation_roster(ROOM, &homes, &SecretKey::new([9; 32])).unwrap();
        let journals: Vec<_> = (0..count).map(|_| TestDirectory::new()).collect();
        let mut game = Self {
            relays: (0..count)
                .map(|relay| {
                    RelayServer::with_journal(keys[relay].clone(), 2, &journals[relay].0).unwrap()
                })
                .collect(),
            _journals: journals,
            players: (0..count)
                .map(|relay| client(&keys[relay], relay as u8))
                .collect(),
            addresses,
            wire: Vec::new(),
            loses: Box::new(loses),
            jitter: 0,
            seed: 0x9e37_79b9,
            far: 0,
            now: 0,
        };
        for (relay, key) in keys.iter().enumerate() {
            let clock = game.clock(relay);
            let (server, player) = (&mut game.relays[relay], &mut game.players[relay]);
            player.set_federation(&roster).unwrap();
            connect(server, player, clock);
            let cert = certificate(key, (1 << count) - 1, 2000);
            configure(server, player, &cert, clock);
        }
        while game.heads().iter().any(|&head| head < 45) {
            game.step(1);
            assert!(game.now < 5_000, "the match starts");
        }
        game
    }

    /// A match whose players' games all read pause and speed.
    fn supporting(relays: usize) -> Self {
        let mut game = Self::new(relays);
        game.probe_all();
        game
    }

    fn probe_all(&mut self) {
        for relay in 0..self.relays.len() {
            self.pause(relay, 0, 0, false);
            self.speed(relay, 0, 0);
        }
        self.run(300);
    }

    fn clock(&self, relay: usize) -> u64 {
        self.now + relay as u64 * CLOCK_STEP
    }

    fn room(&self, relay: usize) -> &OrderingRoom {
        self.relays[relay].rooms[&ROOM].ordering.as_ref().unwrap()
    }

    fn room_mut(&mut self, relay: usize) -> &mut OrderingRoom {
        let room = self.relays[relay].rooms.get_mut(&ROOM).unwrap();
        room.ordering.as_mut().unwrap()
    }

    fn heads(&self) -> Vec<u32> {
        (0..self.relays.len())
            .map(|relay| self.room(relay).head)
            .collect()
    }

    fn all(&self, holds: impl Fn(&OrderingRoom) -> bool) -> bool {
        (0..self.relays.len()).all(|relay| holds(self.room(relay)))
    }

    fn route(&mut self, from: usize, datagrams: Vec<ForwardDatagram>) {
        for datagram in datagrams {
            let to = self
                .addresses
                .iter()
                .position(|address| *address == datagram.endpoint);
            if let Some(to) = to
                && !(self.loses)(from, to, &datagram.bytes)
            {
                let mut late = u64::from(random(&mut self.seed)) % (self.jitter + 1);
                if from.max(to) == self.relays.len() - 1 {
                    late += self.far;
                }
                self.wire
                    .push((self.now + DELAY_MS + late, from, to, datagram.bytes));
            }
        }
    }

    fn step(&mut self, elapsed: u64) {
        self.now += elapsed;
        for relay in 0..self.relays.len() {
            let clock = self.clock(relay);
            // Connected players answer their relay's keepalives.
            if let Some(room) = self.relays[relay].rooms.get_mut(&ROOM)
                && let Some(ordering) = room.ordering.as_mut()
            {
                ordering.sources[relay].heard_ms = clock;
            }
            self.relays[relay].advance_clock(clock, unix(clock));
            let datagrams = self.relays[relay].drain_federation(clock, unix(clock));
            self.route(relay, datagrams);
        }
        let (due, later) = std::mem::take(&mut self.wire)
            .into_iter()
            .partition(|(at, ..)| *at <= self.now);
        self.wire = later;
        for (_, from, to, bytes) in due {
            let clock = self.clock(to);
            match self.relays[to].process_at(self.addresses[from], &bytes, unix(clock), clock) {
                Ok(output) => self.route(to, output),
                // A relay given up as lost.
                Err(error) => assert!(matches!(error, RelayError::Unregistered), "{error:?}"),
            }
        }
    }

    fn run(&mut self, ms: u64) {
        for _ in 0..ms {
            self.step(1);
        }
    }

    /// Runs until `done`, at most `limit` ms, and returns how long it took.
    fn until(&mut self, limit: u64, done: impl Fn(&Self) -> bool) -> u64 {
        let from = self.now;
        while !done(self) {
            self.step(1);
            assert!(self.now - from <= limit, "not within {limit} ms");
        }
        self.now - from
    }

    fn renewed(&mut self, relay: usize) -> u64 {
        let clock = self.clock(relay);
        if self.players[relay].ticket.expires <= unix(clock) + 5 {
            renew(&mut self.relays[relay], &mut self.players[relay], clock);
        }
        clock
    }

    fn pause(&mut self, relay: usize, id: u64, epoch: u64, paused: bool) -> Told {
        let clock = self.renewed(relay);
        let (server, player) = (&mut self.relays[relay], &mut self.players[relay]);
        match pause_control(server, player, id, epoch, paused, clock) {
            OrderEvent::PauseStatus {
                supported_sources: supported,
                request_id: id,
                epoch,
                ..
            } => Told {
                supported,
                id,
                epoch,
            },
            other => panic!("{other:?}"),
        }
    }

    fn speed(&mut self, relay: usize, id: u64, rate: u16) -> (u32, u64, Option<SpeedRefusal>) {
        let clock = self.renewed(relay);
        let (server, player) = (&mut self.relays[relay], &mut self.players[relay]);
        match speed_control(server, player, id, rate, clock) {
            OrderEvent::SpeedStatus {
                supported_sources,
                request_id,
                refused,
                ..
            } => (supported_sources, request_id, refused),
            other => panic!("{other:?}"),
        }
    }

    /// Asks as a game does, again every 100 ms, until its relay answers.
    fn pause_answered(&mut self, relay: usize, id: u64, epoch: u64, paused: bool) -> Told {
        for _ in 0..100 {
            let told = self.pause(relay, id, epoch, paused);
            if told.id == id {
                return told;
            }
            self.run(100);
        }
        panic!("pause request {id} of source {relay} is never answered");
    }

    fn speed_answered(&mut self, relay: usize, id: u64, rate: u16) -> Option<SpeedRefusal> {
        for _ in 0..100 {
            let (_, told, refused) = self.speed(relay, id, rate);
            if told == id {
                return refused;
            }
            self.run(100);
        }
        panic!("speed request {id} of source {relay} is never answered");
    }

    fn submit(&mut self, relay: usize) {
        let clock = self.renewed(relay);
        let mut bytes = Vec::new();
        self.players[relay]
            .test_submit(1, b"move", &mut bytes)
            .unwrap();
        events(
            &mut self.relays[relay],
            &mut self.players[relay],
            &bytes,
            clock,
        );
    }

    fn leave(&mut self, relay: usize) {
        let clock = self.renewed(relay);
        let mut bytes = Vec::new();
        self.players[relay].leave_ordering(&mut bytes).unwrap();
        self.relays[relay]
            .process_at(endpoint(&self.players[relay]), &bytes, unix(clock), clock)
            .unwrap();
    }

    /// Every record of one kind in a relay's stream: its frame and tail.
    fn records(&mut self, relay: usize, kind: u8) -> Vec<(u32, Vec<u8>)> {
        self.room_mut(relay)
            .full_history()
            .into_iter()
            .filter(|record| record[0] == kind)
            .map(|record| {
                let frame = u32::from_le_bytes(record[9..13].try_into().unwrap());
                (frame, record[CANONICAL_HEAD..].to_vec())
            })
            .collect()
    }

    /// Frame, epoch, paused and source of each PAUSE marker.
    fn pauses(&mut self, relay: usize) -> Vec<(u32, u64, bool, u8)> {
        self.records(relay, PAUSE_EVENT)
            .into_iter()
            .map(|(frame, tail)| {
                let epoch = u64::from_le_bytes(tail[..8].try_into().unwrap());
                (frame, epoch, tail[8] == 1, tail[9])
            })
            .collect()
    }

    /// Rate and source of each marker of `kind`, SPEED or RATE.
    fn rates(&mut self, relay: usize, kind: u8) -> Vec<(u16, u8)> {
        self.records(relay, kind)
            .into_iter()
            .map(|(_, tail)| (u16::from_le_bytes([tail[0], tail[1]]), tail[2]))
            .collect()
    }

    /// Every relay holds the same records, as far as each has merged.
    fn assert_one_stream(&mut self) {
        let streams: Vec<_> = (0..self.relays.len())
            .map(|relay| {
                assert!(!self.room(relay).storage_failed, "relay {relay} stores");
                self.room_mut(relay).full_history()
            })
            .collect();
        for (relay, stream) in streams.iter().enumerate().skip(1) {
            let shared = stream.len().min(streams[0].len());
            assert!(shared > 0);
            for (at, record) in stream[..shared].iter().enumerate() {
                assert_eq!(record, &streams[0][at], "relay {relay} at record {at}");
            }
        }
    }

    /// Every relay seals on the coordinator's timeline and at its rate.
    fn assert_one_timeline(&self) {
        let first = self.room(0);
        for relay in 1..self.relays.len() {
            let other = self.room(relay);
            let start = first.starts_at.unwrap() + relay as u64 * CLOCK_STEP;
            assert!(other.starts_at.unwrap().abs_diff(start) <= 1);
            assert_eq!(other.pace.anchor, first.pace.anchor);
            assert_eq!(
                (other.pace.rate, other.pace.ceiling),
                (first.pace.rate, first.pace.ceiling)
            );
        }
    }
}

fn is_controls(bytes: &[u8]) -> bool {
    bytes[29] == CONTROLS_KIND
}

fn random(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// A number the test and the harness's loss closure share.
fn shared() -> (
    std::rc::Rc<std::cell::Cell<u8>>,
    std::rc::Rc<std::cell::Cell<u8>>,
) {
    let phase = std::rc::Rc::new(std::cell::Cell::new(0));
    (phase.clone(), phase)
}

#[test]
fn a_followers_player_sets_one_speed_on_every_relay() {
    let mut game = Linked::supporting(3);
    assert_eq!(game.speed(1, 0, 0).0, 7, "every player takes part");
    assert_eq!(
        game.speed(2, 1, 30),
        (7, 0, None),
        "the coordinator has not answered yet"
    );
    assert_eq!(game.speed_answered(2, 1, 30), None);
    game.run(500);
    for relay in 0..3 {
        assert_eq!(game.rates(relay, SPEED_EVENT), [(30, 2)]);
        let pace = &game.room(relay).pace;
        assert_eq!((pace.ceiling, pace.rate), (30, 30));
    }
    game.assert_one_timeline();
    let sealed = game.room(1).sealed;
    game.run(1000);
    assert!((29..=31).contains(&(game.room(1).sealed - sealed)));
    game.assert_one_stream();
}

/// The answer names the request only once the asker's own stream holds the
/// change, so its game never sees the old speed again in between.
#[test]
fn a_speed_answer_never_overtakes_its_marker() {
    let mut game = Linked::supporting(2);
    for relay in 0..2 {
        let rate = [30, 20][relay];
        let marker = (rate, relay as u8);
        while game.speed(relay, 1, rate).1 == 0 {
            assert!(!game.rates(relay, SPEED_EVENT).contains(&marker));
            game.run(1);
        }
        assert!(game.rates(relay, SPEED_EVENT).contains(&marker));
    }
    game.assert_one_stream();
}

#[test]
fn the_coordinator_refuses_a_followers_speed_with_a_single_relays_reasons() {
    let mut game = Linked::supporting(2);
    assert_eq!(
        game.speed_answered(1, 1, 60),
        Some(SpeedRefusal::Unavailable),
        "faster than the match allows"
    );
    assert_eq!(game.speed_answered(1, 2, 30), None);
    assert_eq!(
        game.speed_answered(1, 3, 20),
        Some(SpeedRefusal::Cooldown),
        "too soon after the asker's last change"
    );
    assert_eq!(game.speed_answered(0, 1, 20), None, "another player's own");
    game.run(SPEED_COOLDOWN_MS);
    assert_eq!(game.speed_answered(1, 4, 45), None);
    assert_eq!(game.pause_answered(0, 1, 0, true).epoch, 1);
    assert_eq!(game.speed_answered(1, 5, 20), Some(SpeedRefusal::Paused));
    for relay in 0..2 {
        assert_eq!(game.rates(relay, SPEED_EVENT), [(30, 1), (20, 0), (45, 1)]);
    }
    game.assert_one_stream();
}

/// Pacing slows the match below the speed a player set, to a rate the
/// certificate's own rows leave out.
#[test]
fn pacing_slows_below_a_speed_set_across_relays() {
    let mut game = Linked::supporting(2);
    assert_eq!(game.speed_answered(1, 1, 20), None);
    for _ in 0..8 {
        game.run(1000);
        let clock = game.clock(0);
        for (source, pace, frames_per_second) in
            [(0, OrderPace::KeepingUp, 20), (1, OrderPace::Behind, 12)]
        {
            let report = crate::link::PaceSegment {
                pace,
                frames_per_second,
                tick_micros: 0,
            };
            game.room_mut(0).report_pace(source, report, clock);
        }
    }
    for relay in 0..2 {
        let rates = game.rates(relay, RATE_EVENT);
        assert_eq!(rates.first(), Some(&(12, 1)), "two rows below 20");
        assert_eq!(game.room(relay).pace.ceiling, 20);
    }
    game.assert_one_stream();
    game.assert_one_timeline();
}

/// A rate change and a speed change never share a frame, where each marker
/// would be read against the other's rate.
#[test]
fn a_speed_follows_a_rate_change_still_on_its_way() {
    let mut game = Linked::supporting(2);
    let clock = game.clock(0);
    let start = game.room(0).starts_at.unwrap();
    game.room_mut(0).change_rate(30, 1, clock, start, true);
    game.speed(0, 1, 15);
    game.speed(1, 1, 20);
    game.run(1000);
    for relay in 0..2 {
        let changes: Vec<_> = game
            .room_mut(relay)
            .full_history()
            .into_iter()
            .filter(|record| [RATE_EVENT, SPEED_EVENT].contains(&record[0]))
            .map(|record| {
                (
                    record[0],
                    u32::from_le_bytes(record[9..13].try_into().unwrap()),
                    record[13],
                )
            })
            .collect();
        let kinds: Vec<_> = changes
            .iter()
            .map(|&(kind, _, rate)| (kind, rate))
            .collect();
        assert_eq!(
            kinds,
            [(RATE_EVENT, 30), (SPEED_EVENT, 15), (SPEED_EVENT, 20)]
        );
        assert!(changes.windows(2).all(|pair| pair[0].1 < pair[1].1));
    }
    game.assert_one_stream();
    game.assert_one_timeline();
}

#[test]
fn every_relay_stops_and_resumes_at_one_frame() {
    let mut game = Linked::supporting(3);
    assert_eq!(
        game.pause(2, 1, 0, true),
        Told {
            supported: 7,
            id: 0,
            epoch: 0
        }
    );
    let took = game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    // To the coordinator, its turn, and back.
    assert!(took <= 2 * DELAY_MS + 68 + 10, "stopped after {took} ms");
    let stop = game.room(0).head;
    assert_eq!(game.heads(), [stop; 3]);
    assert_eq!(game.room(0).sealed, stop);
    assert_eq!(game.pause(2, 1, 0, true).id, 1);
    game.submit(1);
    game.run(5_000);
    assert_eq!(game.heads(), [stop; 3], "nobody plays on");

    let asked = game.now;
    game.pause(1, 1, 1, false);
    game.until(1000, |game| game.all(|room| room.paused_at.is_none()));
    // To the coordinator, a round trip for the others to hear, a turn, and
    // one way again to merge it.
    let took = game.now - asked;
    assert!(took <= 4 * DELAY_MS + 68 + 10, "resumed after {took} ms");
    game.assert_one_timeline();
    let heads = game.heads();
    assert!(
        heads.iter().all(|&head| head <= stop + 3),
        "no frame makes up for the pause: {heads:?} after {stop}"
    );
    // The marker came as late as every turn after it, so a second's follow.
    game.run(1000);
    for head in game.heads() {
        assert!((42..=46).contains(&(head - stop)), "{} frames", head - stop);
    }
    for relay in 0..3 {
        assert_eq!(
            game.pauses(relay),
            [(stop, 1, true, 2), (stop, 2, false, 1)]
        );
    }
    let commands = game.records(0, BATCH_EVENT);
    assert_eq!(commands.len(), 1);
    assert!(commands[0].0 > stop, "input during the pause waits for it");
    game.assert_one_stream();
}

#[test]
fn a_pause_answer_waits_for_its_marker_on_both_relays() {
    for asker in 0..2 {
        let mut game = Linked::supporting(2);
        loop {
            let told = game.pause(asker, 1, 0, true);
            assert_eq!(told.id, told.epoch, "the answer and its epoch together");
            if told.id == 1 {
                break;
            }
            game.run(1);
        }
        game.assert_one_stream();
    }
}

#[test]
fn a_pause_waits_out_the_cooldown_and_stale_epochs_change_nothing() {
    let mut game = Linked::supporting(2);
    game.pause_answered(1, 1, 0, true);
    assert_eq!(
        game.pause_answered(0, 1, 0, true).epoch,
        1,
        "already paused at another epoch"
    );
    game.pause_answered(0, 2, 1, false);
    game.until(1000, |game| game.all(|room| room.paused_at.is_none()));
    assert_eq!(
        game.pause_answered(1, 2, 2, true).epoch,
        2,
        "refused for 30 seconds"
    );
    for _ in 0..PAUSE_COOLDOWN_MS / 10 {
        game.step(10);
    }
    assert_eq!(game.pause_answered(1, 3, 2, true).epoch, 3);
    game.assert_one_stream();
}

/// Two players on different relays ask at once: one pause wins everywhere.
#[test]
fn simultaneous_requests_are_decided_once() {
    let mut game = Linked::supporting(3);
    for relay in 0..3 {
        game.pause(relay, 1, 0, true);
        game.speed(relay, 1, [30, 20, 15][relay]);
    }
    game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    game.run(300);
    for relay in 0..3 {
        assert_eq!(game.pauses(relay).len(), 1);
        assert!(game.pauses(relay)[0].2);
        assert_eq!(game.pause(relay, 1, 0, true).id, 1);
    }
    game.assert_one_stream();
}

/// Requests, answers and markers survive heavy loss on every link.
#[test]
fn lost_link_packets_only_delay_pause_and_speed() {
    let mut seed = 0x9e37_79b9_u32;
    let mut game = Linked::losing(3, move |_, _, _| random(&mut seed) % 10 < 3);
    game.probe_all();
    game.run(2000);
    assert_eq!(game.speed_answered(1, 1, 30), None);
    assert_eq!(game.pause_answered(2, 1, 0, true).epoch, 1);
    game.until(3000, |game| game.all(|room| room.paused_at.is_some()));
    game.run(1000);
    game.pause_answered(1, 1, 1, false);
    game.until(3000, |game| game.all(|room| room.paused_at.is_none()));
    assert_eq!(game.speed_answered(2, 1, 45), None);
    game.run(3000);
    let heads = game.heads();
    assert!(heads.iter().all(|head| head.abs_diff(heads[0]) <= 30));
    for relay in 0..3 {
        assert_eq!(game.pauses(relay).len(), 2);
        assert_eq!(game.rates(relay, SPEED_EVENT), [(30, 1), (45, 2)]);
    }
    game.assert_one_stream();
    game.assert_one_timeline();
}

/// A player who leaves during a pause departs once it ends, and the match
/// everyone has left ends without anybody resuming it.
#[test]
fn a_paused_match_everyone_leaves_ends_on_every_relay() {
    let mut game = Linked::supporting(3);
    game.pause_answered(1, 1, 0, true);
    game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    let stop = game.room(0).head;
    game.leave(1);
    game.run(1500);
    game.leave(0);
    game.run(1500);
    assert_eq!(game.heads(), [stop; 3], "one player still holds the pause");
    game.leave(2);
    game.until(3000, |game| game.all(|room| room.finished_at.is_some()));
    game.assert_one_stream();
    for relay in 0..3 {
        assert_eq!(
            game.pauses(relay),
            [(stop, 1, true, 1), (stop, 2, false, 1)]
        );
        assert_eq!(game.records(relay, DEPARTURE_EVENT).len(), 3);
    }
}

/// The player who paused may leave; another resumes.
#[test]
fn another_player_resumes_after_the_one_who_paused_left() {
    for (pauser, other) in [(0, 1), (1, 0)] {
        let mut game = Linked::supporting(2);
        game.pause_answered(pauser, 1, 0, true);
        game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
        game.leave(pauser);
        game.run(1000);
        game.pause_answered(other, 1, 1, false);
        let head = game.heads()[other];
        game.run(1000);
        assert!(game.heads()[other] > head + 40);
        assert_eq!(game.records(other, DEPARTURE_EVENT).len(), 1);
        game.assert_one_stream();
    }
}

/// With one relay too old to report, nobody pauses or changes speed, no
/// entry it cannot read reaches it, and the match plays on.
#[test]
fn an_older_relay_in_the_match_turns_pause_and_speed_off() {
    for older in 0..3 {
        let mut game = Linked::losing(3, move |from, to, bytes| {
            (from == older || to == older) && is_controls(bytes)
        });
        let asker = (older + 1) % 3;
        let told = game.pause(asker, 0, 0, false);
        assert_eq!(told.supported, 1 << asker, "its game goes on asking");
        for relay in 0..3 {
            game.pause(relay, 0, 0, false);
            game.speed(relay, 0, 0);
        }
        game.run(1000);
        // A game that asks anyway is refused, or not answered where the
        // older relay is the coordinator.
        game.pause(asker, 1, 0, true);
        game.speed(asker, 1, 30);
        for _ in 0..2_000 {
            game.step(5);
        }
        assert_eq!(game.pause(asker, 0, 0, false).supported, 0, "then stops");
        assert_eq!(game.speed(asker, 0, 0).0, 0);
        for relay in 0..3 {
            assert_eq!(game.pauses(relay), []);
            assert_eq!(game.rates(relay, SPEED_EVENT), []);
        }
        let heads = game.heads();
        assert!(heads.iter().all(|&head| head > 400), "{heads:?}");
        game.assert_one_stream();
    }
}

/// An older relay whose players have all left still reads the stream.
#[test]
fn an_older_relay_without_players_still_gets_no_pause() {
    let mut game = Linked::losing(3, |from, to, bytes| {
        (from == 2 || to == 2) && is_controls(bytes)
    });
    for relay in 0..2 {
        game.pause(relay, 0, 0, false);
        game.speed(relay, 0, 0);
    }
    game.leave(2);
    game.run(1000);
    assert_eq!(game.room(0).active, 3);
    assert_eq!(game.pause_answered(0, 1, 0, true).epoch, 0);
    assert_eq!(
        game.speed_answered(0, 1, 30),
        Some(SpeedRefusal::Unavailable)
    );
    game.run(500);
    assert_eq!(game.pauses(2), []);
    game.assert_one_stream();
}

/// A two-relay match goes on without a relay lost for ten minutes; whichever
/// relay is left lets its own players resume a pause.
#[test]
fn the_relay_left_in_a_two_relay_match_resumes_it_alone() {
    let cut = std::rc::Rc::new(std::cell::Cell::new(false));
    let lost = cut.clone();
    let mut game = Linked::losing(2, move |_, _, _| lost.get());
    game.probe_all();
    assert_eq!(game.pause_answered(1, 1, 0, true).epoch, 1);
    game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    let stop = game.room(0).head;
    cut.set(true);
    game.run(10);
    assert_eq!(game.pause(1, 2, 1, false).id, 1, "nobody can answer yet");
    for _ in 0..=ABSENT_MS / 500 {
        game.step(500);
    }
    assert_eq!(game.heads(), [stop; 2], "still paused");
    for relay in 0..2 {
        let id = game.pause(relay, 0, 0, false).id + 1;
        game.pause(relay, id, 1, false);
        game.run(1000);
        let room = game.room(relay);
        assert!(room.paused_at.is_none());
        assert!((40..=50).contains(&(room.head - stop)), "{}", room.head);
        assert_eq!(room.active, 1 << relay);
        assert_eq!(
            game.pauses(relay),
            [(stop, 1, true, 1), (stop, 2, false, relay as u8)]
        );
        assert_eq!(
            game.records(relay, DEPARTURE_EVENT)
                .iter()
                .map(|(_, tail)| tail.clone())
                .collect::<Vec<_>>(),
            [vec![1 - relay as u8, 1]],
            "the lost relay's player departs as lost"
        );
    }
}

/// A game that rejoins numbers its requests past the one its first status
/// names, so a request its last process left unanswered counts as answered.
#[test]
fn a_rejoined_games_probe_closes_the_request_left_open() {
    let cut = std::rc::Rc::new(std::cell::Cell::new(false));
    let lost = cut.clone();
    let mut game = Linked::losing(2, move |_, _, _| lost.get());
    game.probe_all();
    cut.set(true);
    assert_eq!(game.pause(1, 1, 0, true).id, 0);
    assert_eq!(game.speed(1, 1, 30).1, 0);
    assert_eq!(game.pause(1, 0, 0, false).id, 1);
    assert_eq!(game.speed(1, 0, 0).1, 1);
    cut.set(false);
    game.run(1000);
    assert_eq!(game.pauses(0), [], "nor does it act later");
    assert_eq!(game.rates(0, SPEED_EVENT), []);
    assert_eq!(game.pause_answered(1, 2, 0, true).epoch, 1);
    game.assert_one_stream();
}

/// A relay speaks only for the players it homes, and only the coordinator
/// answers.
#[test]
fn a_controls_packet_past_its_senders_part_is_refused() {
    let mut game = Linked::supporting(3);
    let clock = game.clock(1);
    let masks = |mask: u32| [mask.to_le_bytes(), [0; 4], [0; 4]].concat();
    let with = |entry: Entry| [masks(0), entry.write()].concat();
    let answer = Answer {
        id: 9,
        after: 0,
        refused: None,
    };
    let mut cases = vec![
        masks(1 << 1),
        masks(0)[..11].to_vec(),
        with(Entry::Speed(0, 9, 30)),
        with(Entry::Answer(SPEEDS, 1, answer)),
        [masks(0), vec![4, 2, 1]].concat(),
        [masks(0), vec![PAUSE_ASK, 2, 1, 0, 2]].concat(),
        [masks(0), vec![SPEED_ASK, 2, 0, 30, 0]].concat(),
    ];
    let good = masks(1 << 2);
    cases.push(good.clone());
    for payload in cases {
        let room = game.relays[2].rooms.get_mut(&ROOM).unwrap();
        let federation = room.federation.as_mut().unwrap();
        let position = federation
            .links
            .iter()
            .position(|link| link.index == 1)
            .unwrap();
        let packet = federation
            .packet(position, CONTROLS_KIND, &payload)
            .unwrap();
        let result =
            game.relays[1].process_at(game.addresses[2], &packet.bytes, unix(clock), clock);
        assert_eq!(result.is_ok(), payload == good, "{payload:?}");
    }
}

/// Link packets that overtake each other change nothing: a new start may
/// come before the resume, and a pause with the resume that ends it.
#[test]
fn link_packets_out_of_order_only_delay_pause_and_speed() {
    let mut seed = 0x1234_5678_u32;
    let mut game = Linked::losing(3, move |_, _, _| random(&mut seed) % 10 < 1);
    game.jitter = 150;
    game.probe_all();
    game.run(2000);
    let mut epoch = 0;
    for round in 0..4 {
        let (first, second) = (round % 3, (round + 1) % 3);
        let id = game.pause(first, 0, 0, false).id + 1;
        let speed = game.speed(first, 0, 0).1 + 1;
        let rate = [30, 20, 15, 45][round];
        assert_eq!(game.speed_answered(first, speed, rate), None);
        epoch = game.pause_answered(first, id, epoch, true).epoch;
        assert_eq!(epoch as usize, 2 * round + 1);
        // As soon as the second player's own game shows the pause.
        while game.room(second).pause_epoch != epoch {
            game.run(1);
        }
        let id = game.pause(second, 0, 0, false).id + 1;
        epoch = game.pause_answered(second, id, epoch, false).epoch;
        assert_eq!(epoch as usize, 2 * round + 2);
        for _ in 0..PAUSE_COOLDOWN_MS / 10 + 100 {
            game.step(10);
        }
        game.assert_one_stream();
    }
    let heads = game.heads();
    assert!(heads.iter().all(|head| head.abs_diff(heads[0]) <= 30));
    for relay in 0..3 {
        assert_eq!(game.pauses(relay).len(), 8);
        let speeds = game.rates(relay, SPEED_EVENT);
        assert_eq!(speeds, [(30, 0), (20, 1), (15, 2), (45, 0)]);
    }
}

/// While another relay is out of reach, a resume still ends the pause for
/// the players who hear of it, though no frame merges: their games then see a
/// stalled match, which a player can leave. The match goes on once the relay
/// is back.
#[test]
fn a_resume_ends_the_pause_while_another_relay_is_out_of_reach() {
    for (relays, asker) in [(2, 0), (3, 0), (3, 1)] {
        let out = relays - 1;
        let (cut, lost) = shared();
        let mut game = Linked::losing(relays, move |from, to, _| {
            lost.get() == 1 && (from == out || to == out)
        });
        game.probe_all();
        game.pause_answered(asker, 1, 0, true);
        game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
        let stop = game.room(0).head;
        cut.set(1);
        game.run(1000);
        let told = game.pause_answered(asker, 2, 1, false);
        assert_eq!(told.epoch, 2);
        game.run(1000);
        for relay in 0..relays {
            let room = game.room(relay);
            assert_eq!(room.paused_at.is_some(), relay == out);
            // The relay out of reach may have sealed a turn past the stop
            // before it heard of the pause.
            assert!((stop..=stop + 6).contains(&room.head), "{}", room.head);
        }
        let stalled = game.heads();
        for _ in 0..200 {
            game.step(100);
        }
        assert_eq!(game.heads(), stalled, "no frame merges without it");
        cut.set(0);
        game.run(2000);
        let heads = game.heads();
        assert!(heads.iter().all(|&head| head > stop + 800), "{heads:?}");
        for relay in 0..relays {
            assert_eq!(
                game.pauses(relay),
                [(stop, 1, true, asker as u8), (stop, 2, false, asker as u8)]
            );
        }
        game.assert_one_stream();
        game.assert_one_timeline();
    }
}

/// A player who left during the pause is gone to the other relays' players
/// too, not silent, though the departure waits for the resume.
#[test]
fn a_player_who_left_during_a_pause_is_not_called_silent() {
    let mut game = Linked::supporting(2);
    game.pause_answered(0, 1, 0, true);
    game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    game.leave(1);
    for _ in 0..2 * SILENT_NOTICE_MS / 10 {
        game.step(10);
    }
    let room = &game.relays[0].rooms[&ROOM];
    let ordering = room.ordering.as_ref().unwrap();
    assert_eq!(ordering.active, 3, "the departure has not merged");
    assert_eq!(ordering.present(), 1, "its status drops them at once");
    assert_eq!(
        ordering.silent_sources(room.federation.as_ref(), game.clock(0)),
        0
    );
}

/// Two current relays that cannot reach each other at first are not older
/// ones: their games keep asking, and are offered both once the link is up.
#[test]
fn a_link_that_is_down_is_not_an_older_relay() {
    let (phase, link) = shared();
    let mut game = Linked::losing(3, move |from, to, bytes| {
        from != 0 && to != 0 && (link.get() == 1 || link.get() == 0 && is_controls(bytes))
    });
    phase.set(1);
    for relay in 0..3 {
        game.pause(relay, 0, 0, false);
        game.speed(relay, 0, 0);
    }
    for _ in 0..150 {
        game.step(100);
    }
    assert_eq!(game.pause(1, 0, 0, false).supported, 2);
    assert_eq!(game.speed(2, 0, 0).0, 4);
    phase.set(2);
    game.run(1000);
    assert_eq!(game.pause(1, 0, 0, false).supported, 7);
    assert_eq!(game.speed(2, 0, 0).0, 7);
}

/// The coordinator is lost after it answered a pause and before the pause
/// itself arrived: the relay left alone decides that request again.
#[test]
fn an_answer_whose_entry_never_came_is_decided_by_the_relay_left() {
    let (phase, link) = shared();
    let mut game = Linked::losing(2, move |from, _, bytes| match link.get() {
        0 => false,
        1 => from == 0 && !is_controls(bytes),
        _ => true,
    });
    game.probe_all();
    phase.set(1);
    game.pause(1, 1, 0, true);
    game.run(400);
    phase.set(2);
    assert_eq!(game.pause(1, 1, 0, true).id, 0);
    assert_eq!(game.room(1).controls.asked[1][PAUSES].answer.after, 1);
    for _ in 0..=ABSENT_MS / 500 {
        game.step(500);
    }
    let told = game.pause_answered(1, 1, 0, true);
    assert_eq!(told.epoch, 1);
    assert!(game.room(1).paused_at.is_some());
    assert_eq!(game.pause_answered(1, 2, 1, false).epoch, 2);
}

/// A pause decided while a rate change is still scheduled stops after it, and
/// a relay whose clock ran ahead keeps the turns it already sealed, with their
/// commands, for after the pause.
#[test]
fn a_pause_follows_a_scheduled_rate_and_keeps_turns_sealed_past_it() {
    let mut game = Linked::supporting(2);
    let start = game.room(1).starts_at.unwrap();
    game.room_mut(1).starts_at = Some(start - 400);
    game.run(20);
    game.submit(1);
    game.run(80);
    let clock = game.clock(0);
    let coordinator = game.room(0).starts_at.unwrap();
    game.room_mut(0)
        .change_rate(30, 1, clock, coordinator, true);
    game.pause(0, 1, 0, true);
    game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
    game.run(500);
    let stop = game.room(0).head;
    assert_eq!(game.heads(), [stop; 2]);
    assert!(game.room(1).sealed > stop, "it had sealed past the stop");
    game.pause_answered(1, 1, 1, false);
    game.run(2000);
    for relay in 0..2 {
        assert_eq!(game.rates(relay, RATE_EVENT), [(30, 1)]);
        assert!(game.records(relay, RATE_EVENT)[0].0 < stop);
        assert_eq!(game.records(relay, BATCH_EVENT).len(), 1);
        assert_eq!(game.pauses(relay).len(), 2);
        assert!(game.heads()[relay] > stop + 40);
    }
    game.assert_one_stream();
    game.assert_one_timeline();
}

/// A game times every frame from the resume's marker, or from the earliest
/// turn since, and released ones never later than that. So no turn may come
/// late against those before it, on any relay, whatever the links' delays and
/// the turns a relay sealed before it heard of the pause.
#[test]
fn turns_arrive_evenly_after_a_resume_on_every_relay() {
    for (relays, asker, far) in [(2, 0, 0), (2, 1, 0), (3, 0, 90), (3, 2, 90)] {
        let mut game = Linked::supporting(relays);
        game.far = far;
        // Until no clock sample is older than the delay.
        game.run(4000);
        game.pause_answered(asker, 1, 0, true);
        game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
        game.run(500);
        let stop = game.room(0).head;
        assert!((1..relays).any(|relay| game.room(relay).sealed > stop));
        game.pause(asker, 2, 1, false);
        let mut heads = game.heads();
        let mut origins = vec![None; relays];
        for _ in 0..2000 {
            game.step(1);
            for relay in 0..relays {
                let room = game.room(relay);
                if room.paused_at.is_some() {
                    continue;
                }
                let Some(origin) = origins[relay] else {
                    assert_eq!(room.head, stop, "the marker comes first");
                    origins[relay] = Some(game.now);
                    continue;
                };
                if room.head == heads[relay] {
                    continue;
                }
                heads[relay] = room.head;
                let played = u64::from(room.head - stop) * 1000 / u64::from(room.pace.rate);
                let late = game.now.saturating_sub(origin + played);
                assert!(late <= 5, "relay {relay}: {} is {late} ms late", room.head);
                origins[relay] = Some(origin.min(game.now - played));
            }
        }
        assert!(heads.iter().all(|&head| head > stop + 40), "{heads:?}");
        game.assert_one_stream();
        game.assert_one_timeline();
    }
}

/// A relay out of reach, or one that hears nothing, would seal on past a stop
/// for as long as its link is down. Nobody pauses or changes speed until it is
/// back.
#[test]
fn nobody_pauses_or_changes_speed_while_a_relay_is_out_of_reach() {
    for deaf in [false, true] {
        let (cut, lost) = shared();
        let mut game = Linked::losing(2, move |from, _, _| lost.get() == 1 && (from == 0 || !deaf));
        game.probe_all();
        cut.set(1);
        game.run(LINK_QUIET_MS + 200);
        assert_eq!(game.pause_answered(0, 1, 0, true).epoch, 0);
        assert_eq!(
            game.speed_answered(0, 1, 30),
            Some(SpeedRefusal::Unavailable)
        );
        cut.set(0);
        game.run(1000);
        assert_eq!(game.pause_answered(0, 2, 0, true).epoch, 1);
        game.until(1000, |game| game.all(|room| room.paused_at.is_some()));
        let heads = game.heads();
        assert_eq!(heads[0], heads[1]);
        assert!(game.room(1).sealed <= heads[0] + 6);
        for relay in 0..2 {
            assert!(game.rates(relay, SPEED_EVENT).is_empty());
        }
        game.assert_one_stream();
    }
}
