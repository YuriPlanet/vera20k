//! VERA: pause and game speed in a federated match (README "Pause and speed
//! across relays"). One relay, the coordinator, decides every player's
//! request, and its decision reaches the others as a control entry of the
//! merged stream, so each relay stops, restarts or changes speed at the same
//! frame. The others forward their players' requests and hear the answers in
//! CONTROLS_KIND, which also tells every relay whose games take part. A relay
//! that never sends that kind is an older one, which could not read these
//! entries: with one in the match nobody pauses it or changes its speed.

use super::*;

pub(super) const CONTROLS_KIND: u8 = 6;
const CONTROLS_MS: u64 = 500;
// A follower repeats an unanswered request this often, as its player's game
// does.
const ASK_MS: u64 = 100;
// A relay that sent this many FRAME packets, seconds of them, and no report is
// an older one. One not heard at all may only be out of reach.
const OLDER_RELAY_FRAMES: u32 = 200;
// With a link this long without a round trip, the relay behind it may not hear
// of a stop for as long as the link stays down, and seals on past it. Its
// players' orders would wait that long after the resume.
const LINK_QUIET_MS: u64 = 1_000;
// Turns come this much later than the fastest seen, at most, as a rule. Too
// much costs nothing: games follow a turn that comes early.
const TURN_SPREAD_MS: u64 = 20;
/// The largest CONTROLS payload that fits one link datagram.
const CONTROLS_CAPACITY: usize = MAX_DATAGRAM - LINK_HEADER - MAC_LEN;
const PAUSE_ASK: u8 = 0;
const SPEED_ASK: u8 = 1;
const PAUSE_ANSWER: u8 = 2;
const SPEED_ANSWER: u8 = 3;

/// What another relay last reported of its own players.
#[derive(Clone, Copy)]
pub(super) struct LinkControls {
    // Whose games read Pause and Speed entries.
    pause: u32,
    speed: u32,
    // Who is still in the match. A player who leaves while it is paused
    // departs in the stream only once it resumes.
    playing: u32,
}

/// The coordinator's answer to a player's last request of one kind.
#[derive(Clone, Copy, Default)]
struct Answer {
    id: u64,
    // The player hears it once the merged stream holds this many of the
    // kind's markers: every one decided by then. An answer never overtakes
    // the marker it speaks of.
    after: u64,
    refused: Option<SpeedRefusal>,
}

/// A player's requests of one kind, as its own relay answers them.
#[derive(Clone, Copy, Default)]
struct Asked {
    answer: Answer,
    // The last request the player's status names.
    told: u64,
}

impl Asked {
    fn open(&self, id: u64) -> bool {
        id > self.answer.id && id > self.told
    }

    fn answered(&mut self, answer: Answer) {
        if answer.id > self.answer.id {
            self.answer = answer;
        }
    }

    /// The request to name to the player with `markers` in the merged
    /// stream, and why it was refused.
    fn tell(&mut self, markers: u64) -> (u64, Option<SpeedRefusal>) {
        if self.answer.after <= markers {
            self.told = self.told.max(self.answer.id);
        }
        let refused = self.answer.refused.filter(|_| self.answer.id == self.told);
        (self.told, refused)
    }
}

#[derive(Clone, Copy)]
struct Stop {
    // The last frame before the pause.
    frame: u32,
    source: u8,
}

/// A resume whose first turns do not merge the moment they could. Each turn
/// comes from the slowest link's relay, that late, and games time every frame
/// from the marker. One that came with the clock, or turns that relay had
/// sealed before it heard of the pause, would leave every later turn late.
#[derive(Clone, Copy)]
struct Resumed {
    stop: u32,
    // The last frame another relay had sealed.
    sealed: u32,
    late_ms: u64,
}

/// A federated room's pause and speed decisions, those still on their way
/// through the merged stream included.
#[derive(Default)]
pub(in super::super) struct Controls {
    stop: Option<Stop>,
    resumed: Option<Resumed>,
    // The other relays' players those report as no longer in the match.
    gone: u32,
    // The epoch of the last pause or resume decided.
    epoch: u64,
    // Speed changes decided, and those the merged stream holds.
    speeds: u64,
    merged_speeds: u64,
    asked: [[Asked; 2]; MAX_PEERS as usize],
}

const PAUSES: usize = 0;
const SPEEDS: usize = 1;

impl Controls {
    /// Sealing and merging stop after this frame until a resume.
    pub(in super::super) fn stop(&self) -> Option<u32> {
        self.stop.map(|stop| stop.frame)
    }

    pub(in super::super) fn gone(&self) -> u32 {
        self.gone
    }

    /// How far to merge of `merged`, and whether a resume's marker may follow
    /// the stop. `due_by` gives the last frame due that many ms ago.
    pub(in super::super) fn release(
        &mut self,
        merged: u32,
        due_by: impl FnOnce(u64) -> u32,
    ) -> (u32, bool) {
        let Some(resumed) = self.resumed else {
            return (merged, true);
        };
        let due = due_by(resumed.late_ms);
        if due >= resumed.sealed {
            self.resumed = None;
            return (merged, true);
        }
        (merged.min(due.max(resumed.stop)), due >= resumed.stop)
    }

    pub(in super::super) fn speeds_merged(&mut self, count: u64) {
        self.merged_speeds += count;
    }

    fn asked(&mut self, source: u8, kind: usize) -> Option<&mut Asked> {
        self.asked.get_mut(usize::from(source))?.get_mut(kind)
    }

    /// The markers of one kind decided so far.
    fn decided(&self, kind: usize) -> u64 {
        if kind == PAUSES {
            self.epoch
        } else {
            self.speeds
        }
    }

    fn open(&self, source: usize, kind: usize, id: u64) -> bool {
        self.asked
            .get(source)
            .and_then(|kinds| kinds.get(kind))
            .is_some_and(|asked| asked.open(id))
    }
}

/// A request or answer in CONTROLS_KIND, `[kind][source]` and its fields.
enum Entry {
    Pause(u8, PauseRequest),
    Speed(u8, u64, u16),
    Answer(usize, u8, Answer),
}

impl Entry {
    fn read(reader: &mut Reader<'_>) -> Result<Self, RelayError> {
        let (kind, source) = (reader.u8()?, reader.u8()?);
        let id = reader.varint()?;
        if source >= MAX_PEERS || id == 0 {
            return Err(RelayError::Malformed);
        }
        Ok(match kind {
            PAUSE_ASK => {
                let expected_epoch = reader.varint()?;
                let paused = match reader.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(RelayError::Malformed),
                };
                Self::Pause(
                    source,
                    PauseRequest {
                        id,
                        expected_epoch,
                        paused,
                    },
                )
            }
            SPEED_ASK => Self::Speed(source, id, reader.u16()?),
            PAUSE_ANSWER | SPEED_ANSWER => {
                let after = reader.varint()?;
                let refused = match reader.u8()? {
                    0 => None,
                    refused => Some(SpeedRefusal::from_byte(refused)?),
                };
                let kind = if kind == PAUSE_ANSWER { PAUSES } else { SPEEDS };
                Self::Answer(kind, source, Answer { id, after, refused })
            }
            _ => return Err(RelayError::Malformed),
        })
    }

    fn write(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        match *self {
            Self::Pause(source, request) => {
                bytes.extend([PAUSE_ASK, source]);
                varint::write(request.id, &mut bytes);
                varint::write(request.expected_epoch, &mut bytes);
                bytes.push(u8::from(request.paused));
            }
            Self::Speed(source, id, frames_per_second) => {
                bytes.extend([SPEED_ASK, source]);
                varint::write(id, &mut bytes);
                bytes.extend_from_slice(&frames_per_second.to_le_bytes());
            }
            Self::Answer(kind, source, answer) => {
                let kind = if kind == PAUSES {
                    PAUSE_ANSWER
                } else {
                    SPEED_ANSWER
                };
                bytes.extend([kind, source]);
                varint::write(answer.id, &mut bytes);
                varint::write(answer.after, &mut bytes);
                bytes.push(answer.refused.map_or(0, |refused| refused as u8));
            }
        }
        bytes
    }
}

impl Federation {
    /// Whether this relay decides pauses and speeds: the coordinator, or the
    /// relay left alone once a two-relay match lost it.
    pub(in super::super) fn decides(&self) -> bool {
        self.own == 0 || self.links.iter().all(|link| link.lost)
    }

    /// The other relays' reports, if each one still linked sends them.
    fn linked_controls(&self) -> Option<Vec<LinkControls>> {
        self.links
            .iter()
            .filter(|link| !link.lost)
            .map(|link| link.controls)
            .collect()
    }

    /// Whether every relay still linked has heard this one lately, and it them.
    fn in_reach(&self, now_ms: u64) -> bool {
        self.links
            .iter()
            .all(|link| link.lost || now_ms.saturating_sub(link.echoed_ms) < LINK_QUIET_MS)
    }

    /// Whether another relay is an older one, which reports no controls.
    fn older_relay(&self) -> bool {
        self.links
            .iter()
            .any(|link| !link.lost && link.frames_unreported >= OLDER_RELAY_FRAMES)
    }

    /// Send CONTROLS_KIND on the next pass.
    pub(in super::super) fn controls_changed(&mut self) {
        self.controls_due = true;
    }

    /// This relay's CONTROLS packets for the others, when due: its players'
    /// support, presence and open requests, and the coordinator's answers.
    pub(super) fn control_packets(
        &mut self,
        ordering: Option<&OrderingRoom>,
        now_ms: u64,
    ) -> Vec<ForwardDatagram> {
        let mut entries = Vec::new();
        let (mut pause, mut speed, mut playing) = (0, 0, self.local);
        if let Some(ordering) = ordering {
            pause = ordering.local_support(|source| source.pause_supported);
            speed = ordering.local_support(|source| source.speed_supported);
            playing = ordering.active & self.local;
            entries = if self.own == 0 {
                ordering.control_answers()
            } else {
                ordering.open_requests()
            };
        }
        let asking = self.own != 0 && !entries.is_empty();
        let interval = if asking { ASK_MS } else { CONTROLS_MS };
        if !self.controls_due
            && self
                .controls_sent_ms
                .is_some_and(|at| now_ms.saturating_sub(at) < interval)
        {
            return Vec::new();
        }
        self.controls_due = false;
        self.controls_sent_ms = Some(now_ms);
        let mut head = Vec::new();
        for mask in [pause, speed, playing] {
            head.extend_from_slice(&(mask & self.local).to_le_bytes());
        }
        let mut payloads = vec![head.clone()];
        for entry in entries {
            let entry = entry.write();
            match payloads.last_mut() {
                Some(payload) if payload.len() + entry.len() <= CONTROLS_CAPACITY => {
                    payload.extend_from_slice(&entry);
                }
                _ => payloads.push([head.as_slice(), entry.as_slice()].concat()),
            }
        }
        let linked: Vec<usize> = (self.links.iter().enumerate())
            .filter(|(_, link)| !link.lost)
            .map(|(position, _)| position)
            .collect();
        let mut output = Vec::new();
        for position in linked {
            for payload in &payloads {
                if let Ok(datagram) = self.packet(position, CONTROLS_KIND, payload) {
                    output.push(datagram);
                }
            }
        }
        output
    }

    /// Another relay's CONTROLS packet. Support only grows and players only
    /// leave, so a late packet undoes nothing.
    pub(super) fn receive_controls(
        &mut self,
        position: usize,
        payload: &[u8],
        ordering: Option<&mut OrderingRoom>,
        now_ms: u64,
    ) -> Result<(), RelayError> {
        let mut reader = Reader(payload);
        let (pause, speed, playing) = (reader.u32()?, reader.u32()?, reader.u32()?);
        let link = self.links.get_mut(position).ok_or(RelayError::Malformed)?;
        let (sources, from_coordinator) = (link.sources, link.index == 0);
        if (pause | speed | playing) & !sources != 0 {
            return Err(RelayError::Malformed);
        }
        let mut entries = Vec::new();
        while !reader.is_empty() {
            let entry = Entry::read(&mut reader)?;
            let allowed = match entry {
                Entry::Pause(source, _) | Entry::Speed(source, ..) => sources & (1 << source) != 0,
                Entry::Answer(..) => from_coordinator,
            };
            if !allowed {
                return Err(RelayError::Malformed);
            }
            entries.push(entry);
        }
        let last = link.controls.unwrap_or(LinkControls {
            pause: 0,
            speed: 0,
            playing: sources,
        });
        let playing = last.playing & playing;
        link.controls = Some(LinkControls {
            pause: last.pause | pause,
            speed: last.speed | speed,
            playing,
        });
        let Some(ordering) = ordering else {
            return Ok(());
        };
        ordering.controls.gone |= sources & !playing;
        for entry in entries {
            match entry {
                Entry::Answer(kind, source, answer) => {
                    if let Some(asked) = ordering.controls.asked(source, kind) {
                        asked.answered(answer);
                    }
                }
                // Only the relay that decides takes a request, and it answers
                // a repeated one again.
                _ if !self.decides() => {}
                Entry::Pause(source, request) => {
                    ordering.decide_pause(self, source, request, now_ms);
                }
                Entry::Speed(source, id, frames_per_second) => {
                    ordering.decide_speed(self, source, id, frames_per_second, now_ms);
                }
            }
        }
        Ok(())
    }
}

impl OrderingRoom {
    /// The frame after which the match lasts no longer.
    pub(in super::super) fn final_frame(&self) -> u32 {
        (MAX_MATCH_SECONDS * u64::from(self.certificate.tick_hz)) as u32
    }

    /// This relay's own players whose games read a marker.
    fn local_support(&self, supports: fn(&Source) -> bool) -> u32 {
        self.sources
            .iter()
            .enumerate()
            .filter(|&(index, source)| self.local & (1 << index) != 0 && supports(source))
            .fold(0, |mask, (index, _)| mask | 1 << index)
    }

    /// The sources whose games read a marker: this relay's, and in a
    /// federated match those the others report. Until every other relay has
    /// reported only this relay's own count, so a game keeps asking; with an
    /// older relay in the match none do, and it stops.
    fn supporting(
        &self,
        federation: Option<&Federation>,
        supports: fn(&Source) -> bool,
        reported: fn(&LinkControls) -> u32,
    ) -> u32 {
        let own = self.local_support(supports);
        let Some(federation) = federation else {
            return own;
        };
        match federation.linked_controls() {
            Some(links) => links.iter().fold(own, |mask, link| mask | reported(link)),
            None if federation.older_relay() => 0,
            None => own,
        }
    }

    pub(in super::super) fn supported_pause_sources(&self, federation: Option<&Federation>) -> u32 {
        self.supporting(
            federation,
            |source| source.pause_supported,
            |link| link.pause,
        )
    }

    /// VERA: the sources whose games read Speed entries.
    pub(in super::super) fn supported_speed_sources(&self, federation: Option<&Federation>) -> u32 {
        self.supporting(
            federation,
            |source| source.speed_supported,
            |link| link.speed,
        )
    }

    /// Whether every player takes part and every other relay can read the
    /// entry that carries the decision, one whose players have all left
    /// included.
    fn all_take_part(&self, federation: &Federation, supported: u32) -> bool {
        federation.linked_controls().is_some() && supported & self.active == self.active
    }

    /// The clock runs again after `stop`.
    fn run_on(&mut self, federation: &Federation, stop: u32) {
        let links = federation.links.iter().filter(|link| !link.lost);
        self.controls.stop = None;
        self.controls.resumed = Some(Resumed {
            stop,
            sealed: links.map(|link| link.sealed).fold(stop, u32::max),
            late_ms: federation
                .slowest_round_trip()
                .map_or(0, |trip| trip.div_ceil(2) + TURN_SPREAD_MS),
        });
    }

    /// The last pause request answered to `source`, for its status.
    pub(in super::super) fn told_pause(&mut self, source: u8) -> u64 {
        let markers = self.pause_epoch;
        self.controls
            .asked(source, PAUSES)
            .map_or(0, |asked| asked.tell(markers).0)
    }

    /// The last speed request answered to `source`, and why it was refused.
    pub(in super::super) fn told_speed(&mut self, source: u8) -> (u64, Option<SpeedRefusal>) {
        let markers = self.controls.merged_speeds;
        self.controls
            .asked(source, SPEEDS)
            .map_or((0, None), |asked| asked.tell(markers))
    }

    /// A probe comes from a game with no request of its own, so one still
    /// open is its previous process's. It counts as answered: a rejoined game
    /// numbers its requests past the one its first status names.
    pub(in super::super) fn withdraw_requests(&mut self, source: u8, pauses: bool) {
        let Some(state) = self.sources.get(usize::from(source)) else {
            return;
        };
        let (kind, id) = if pauses {
            (PAUSES, state.pause_request.map_or(0, |request| request.id))
        } else {
            (SPEEDS, state.speed_request.map_or(0, |request| request.id))
        };
        if let Some(asked) = self.controls.asked(source, kind) {
            asked.told = asked.told.max(id);
        }
    }

    /// This relay's players' requests the coordinator has not answered.
    fn open_requests(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for (index, source) in self.sources.iter().enumerate() {
            if self.active & self.local & (1 << index) == 0 {
                continue;
            }
            if let Some(request) = source
                .pause_request
                .filter(|request| self.controls.open(index, PAUSES, request.id))
            {
                entries.push(Entry::Pause(index as u8, request));
            }
            if let Some(request) = source
                .speed_request
                .filter(|request| self.controls.open(index, SPEEDS, request.id))
            {
                entries.push(Entry::Speed(
                    index as u8,
                    request.id,
                    request.frames_per_second,
                ));
            }
        }
        entries
    }

    /// The coordinator's last answers to the other relays' players.
    fn control_answers(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for (source, kinds) in self.controls.asked.iter().enumerate() {
            if self.local & (1 << source) != 0 {
                continue;
            }
            for (kind, asked) in kinds.iter().enumerate() {
                if asked.answer.id != 0 {
                    entries.push(Entry::Answer(kind, source as u8, asked.answer));
                }
            }
        }
        entries
    }

    /// Records the answer to `source`'s request, unless that request already
    /// has one, which then goes out again.
    fn answer(
        &mut self,
        federation: &mut Federation,
        source: u8,
        kind: usize,
        id: u64,
        decide: impl FnOnce(&mut Self, &mut Federation) -> Option<SpeedRefusal>,
    ) {
        federation.controls_changed();
        let decided = self.controls.decided(kind);
        let Some(asked) = self.controls.asked(source, kind) else {
            return;
        };
        if asked.answer.after > decided {
            // The coordinator was lost between its answer and the entry, so
            // the relay left alone decides that request itself.
            asked.answer = Answer::default();
        }
        if id <= asked.answer.id {
            return;
        }
        let refused = decide(self, federation);
        let after = self.controls.decided(kind);
        if let Some(asked) = self.controls.asked(source, kind) {
            asked.answered(Answer { id, after, refused });
        }
    }

    /// The coordinator decides `source`'s pause or resume, under a single
    /// relay's rules (`control_pause`).
    pub(in super::super) fn decide_pause(
        &mut self,
        federation: &mut Federation,
        source: u8,
        request: PauseRequest,
        now_ms: u64,
    ) {
        self.answer(
            federation,
            source,
            PAUSES,
            request.id,
            |room, federation| {
                let supported = room.supported_pause_sources(Some(federation));
                if !room.all_take_part(federation, supported)
                    || room.active & (1 << source) == 0
                    || room.finished_at.is_some()
                    || room.starts_at.is_none_or(|start| start > now_ms)
                    || request.expected_epoch != room.controls.epoch
                {
                    return None;
                }
                if !request.paused {
                    room.resume_all(federation, source, now_ms);
                } else if federation.in_reach(now_ms)
                    && room.controls.epoch == room.pause_epoch
                    && room
                        .resumed_at
                        .is_none_or(|at| now_ms.saturating_sub(at) >= PAUSE_COOLDOWN_MS)
                {
                    room.stop_all(source);
                }
                None
            },
        );
    }

    /// Every relay stops after the end of the turn being played, and the
    /// PAUSE marker follows that frame. The frame lies past every scheduled
    /// rate, so none changes while the match stands.
    fn stop_all(&mut self, source: u8) {
        let (anchor, rate) = self.pace.last_change();
        let turn = turn_frames(rate);
        let played = self.sealed.saturating_sub(anchor);
        let frame = anchor.saturating_add((played / turn + 1).saturating_mul(turn));
        let Some(epoch) = self.controls.epoch.checked_add(1) else {
            return;
        };
        if self.controls.stop.is_some()
            || frame >= self.final_frame()
            || !self.reserve_markers(&[PAUSE_ENTRY_BYTES, PAUSE_ENTRY_BYTES])
        {
            return;
        }
        self.pending.entry(frame).or_default().push(Pending {
            source: CONTROL_SOURCE,
            batch_id: PAUSE_BATCH,
            opaque: Self::pause_tail(epoch, true, source),
        });
        self.controls.epoch = epoch;
        self.controls.stop = Some(Stop { frame, source });
    }

    /// Every relay runs on from the frame the match stopped at. The start
    /// moves by the time it stood, plus the slowest link's round trip, by
    /// when the others have heard; their FRAME packets carry the new start.
    /// The entry leaves at once, ahead of the next seal.
    fn resume_all(&mut self, federation: &mut Federation, source: u8, now_ms: u64) {
        let (Some(stop), Some(start)) = (self.controls.stop, self.starts_at) else {
            return;
        };
        let Some(epoch) = self.controls.epoch.checked_add(1) else {
            return;
        };
        if self.sealed < stop.frame {
            return;
        }
        // Never later than now, or the match would count as not started.
        let played = self.frame_due_ms(stop.frame).saturating_sub(start);
        let lead = federation.slowest_round_trip().unwrap_or(0).min(played);
        self.move_start(now_ms.saturating_sub(played - lead).max(start));
        let tail = Self::pause_tail(epoch, false, source);
        let next = stop.frame.saturating_add(1);
        federation.contribute(next, CONTROL_SOURCE, RESUME_BATCH, &tail);
        federation.flush = true;
        self.pending.entry(next).or_default().push(Pending {
            source: CONTROL_SOURCE,
            batch_id: RESUME_BATCH,
            opaque: tail,
        });
        self.controls.epoch = epoch;
        self.run_on(federation, stop.frame);
    }

    /// A paused match everyone has left runs on, so the stream takes their
    /// departures and ends, as on a single relay (`retire`).
    pub(in super::super) fn resume_abandoned(&mut self, federation: &mut Federation, now_ms: u64) {
        let Some(stop) = self.controls.stop else {
            return;
        };
        if federation.decides()
            && self.finished_at.is_none()
            && self.head == stop.frame
            && self.active & self.local == 0
            && federation
                .links
                .iter()
                .all(|link| link.lost || link.controls.is_some_and(|link| link.playing == 0))
        {
            self.resume_all(federation, stop.source, now_ms);
        }
    }

    fn pause_tail(epoch: u64, paused: bool, source: u8) -> Vec<u8> {
        let mut tail = epoch.to_le_bytes().to_vec();
        tail.extend([u8::from(paused), source]);
        tail
    }

    fn move_start(&mut self, start: u64) {
        if let Some(old) = self.starts_at.replace(start) {
            self.pace.displace(start.saturating_sub(old));
        }
    }

    pub(in super::super) fn reserve_markers(&mut self, lengths: &[usize]) -> bool {
        self.journal
            .as_mut()
            .is_none_or(|journal| journal.reserve_entries(lengths))
    }

    /// The coordinator decides `source`'s speed request, under a single
    /// relay's rules (`control_speed`). The change follows the first frame
    /// this relay has not sealed and no scheduled rate holds: two rate markers
    /// of one frame would each be read against the other.
    pub(in super::super) fn decide_speed(
        &mut self,
        federation: &mut Federation,
        source: u8,
        id: u64,
        frames_per_second: u16,
        now_ms: u64,
    ) {
        self.answer(federation, source, SPEEDS, id, |room, federation| {
            let supported = room.supported_speed_sources(Some(federation));
            let frame = room.sealed.max(room.pace.last_change().0).saturating_add(1);
            if room.finished_at.is_some()
                || frame >= room.final_frame()
                || !room.all_take_part(federation, supported)
                || !federation.in_reach(now_ms)
            {
                return Some(SpeedRefusal::Unavailable);
            }
            let refused = room.speed_refusal(source, frames_per_second, supported, now_ms);
            if refused.is_some() || frames_per_second == room.pace.next_ceiling() {
                return refused;
            }
            if !room.reserve_markers(&[SPEED_ENTRY_BYTES]) {
                return Some(SpeedRefusal::Unavailable);
            }
            room.schedule_speed(frame, frames_per_second, source);
            room.pace.speed_changes += 1;
            if let Some(state) = room.sources.get_mut(usize::from(source)) {
                state.speed_changed_at = Some(now_ms);
            }
            None
        });
    }

    fn schedule_speed(&mut self, frame: u32, frames_per_second: u16, source: u8) {
        let mut tail = frames_per_second.to_le_bytes().to_vec();
        tail.push(source);
        self.pending.entry(frame).or_default().push(Pending {
            source: CONTROL_SOURCE,
            batch_id: SPEED_BATCH,
            opaque: tail,
        });
        self.pace.scheduled.push_back(ScheduledRate {
            frame,
            rate: frames_per_second,
            ceiling: true,
        });
        self.controls.speeds += 1;
    }

    /// The coordinator's pause, resume or speed entry, in stream order;
    /// `start` is its present start on this relay's clock. One that does not
    /// follow from those before it cannot be merged, so storage fails.
    pub(super) fn accept_control(
        &mut self,
        federation: &Federation,
        frame: u32,
        batch_id: u64,
        tail: &[u8],
        start: Option<u64>,
    ) {
        if self
            .try_accept_control(federation, frame, batch_id, tail, start)
            .is_none()
        {
            self.storage_failed = true;
        }
    }

    fn try_accept_control(
        &mut self,
        federation: &Federation,
        frame: u32,
        batch_id: u64,
        tail: &[u8],
        start: Option<u64>,
    ) -> Option<()> {
        let mut reader = Reader(tail);
        if batch_id == SPEED_BATCH {
            let (frames_per_second, source) = (reader.u16().ok()?, reader.u8().ok()?);
            let valid = self.in_match(source)
                && FRAME_RATES.contains(&frames_per_second)
                && frames_per_second <= self.certificate.tick_hz
                && frames_per_second != self.pace.next_ceiling()
                && self.reserve_markers(&[SPEED_ENTRY_BYTES]);
            if valid {
                self.schedule_speed(frame, frames_per_second, source);
            }
            return valid.then_some(());
        }
        let (epoch, paused, source) = (
            reader.u64().ok()?,
            reader.u8().ok()? != 0,
            reader.u8().ok()?,
        );
        if Some(epoch) != self.controls.epoch.checked_add(1)
            || paused != (batch_id == PAUSE_BATCH)
            || !self.in_match(source)
        {
            return None;
        }
        if paused {
            if self.controls.stop.is_some()
                || !self.reserve_markers(&[PAUSE_ENTRY_BYTES, PAUSE_ENTRY_BYTES])
            {
                return None;
            }
            self.controls.stop = Some(Stop { frame, source });
        } else {
            let stop = self
                .controls
                .stop
                .filter(|stop| stop.frame.checked_add(1) == Some(frame))?;
            // Exact, unlike the slewing that follows it: this relay stood
            // still too.
            self.move_start(start?);
            self.run_on(federation, stop.frame);
        }
        self.controls.epoch = epoch;
        self.pending.entry(frame).or_default().push(Pending {
            source: CONTROL_SOURCE,
            batch_id,
            opaque: tail.to_vec(),
        });
        Some(())
    }

    fn in_match(&self, source: u8) -> bool {
        source < MAX_PEERS && self.certificate.sources_mask & (1 << source) != 0
    }

    /// Appends the marker of a resume that follows the head, if one does,
    /// naming the frame the match stopped at. Returns whether storage holds.
    pub(in super::super) fn merge_resume(&mut self, now_ms: u64) -> bool {
        if let Some(source) = self.take_resume(self.head + 1)
            && self.append_pause(false, source, now_ms).is_err()
        {
            self.storage_failed = true;
        }
        !self.storage_failed
    }

    fn take_resume(&mut self, frame: u32) -> Option<u8> {
        let entries = self.pending.get_mut(&frame)?;
        let position = entries
            .iter()
            .position(|entry| entry.source == CONTROL_SOURCE && entry.batch_id == RESUME_BATCH)?;
        entries.remove(position).opaque.last().copied()
    }
}

#[cfg(test)]
mod tests;
