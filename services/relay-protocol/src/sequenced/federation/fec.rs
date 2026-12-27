//! Optional, authenticated Reed-Solomon 2+1 sidecars on federation links.
//! The original FRAME is never delayed or changed. A repair carries two
//! (sequence, length) pairs followed by parity over zero-padded FRAME bodies.
//! Session, sender, link version, replay checks and budgets are the same as
//! for other link kinds. Missing or unusable parity leaves normal ARQ intact.
use super::*;
use reed_solomon_erasure::galois_8::ReedSolomon;
use std::sync::LazyLock;

pub(super) const KIND: u8 = 6;
const META: usize = 2 * (8 + 2);
const MAX_BODY: usize = MAX_DATAGRAM - LINK_HEADER - MAC_LEN - META;
const HISTORY: usize = 32;
const MAX_PENDING: usize = 12;
const WINDOW_MS: u64 = 500;
static RS: LazyLock<ReedSolomon> =
    LazyLock::new(|| ReedSolomon::new(2, 1).expect("fixed 2+1 code"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FederationFec {
    Off,
    /// Two successive distinct FRAMEs, repair sent alongside the second.
    Pair,
    /// Same disjoint pairs, with a link interval before the repair.
    Spaced,
    /// Only protect entries over the piggyback budget, pairing each with
    /// an earlier FRAME and spacing the repair from both originals.
    Large,
}

impl RelayServer {
    /// Configure only on coordinated relay fleets. Never changes the client wire.
    pub fn set_federation_fec(&mut self, mode: FederationFec) {
        if self.federation_fec != mode {
            self.federation_fec = mode;
            for room in self.rooms.values_mut() {
                if let Some(fed) = &mut room.federation {
                    for link in &mut fed.links {
                        link.fec = None;
                    }
                }
            }
        }
    }
}

struct Source {
    at: u64,
    seq: u64,
    body: Vec<u8>,
}

struct Repair {
    ids: [u64; 2],
    lengths: [usize; 2],
    parity: Vec<u8>,
}

impl Repair {
    fn encode(a: &Source, b: &Source) -> Option<Vec<u8>> {
        let n = a.body.len().max(b.body.len());
        if n > MAX_BODY || a.seq >= b.seq {
            return None;
        }
        let mut shards = [a.body.clone(), b.body.clone(), vec![0; n]];
        for shard in &mut shards {
            shard.resize(n, 0);
        }
        RS.encode(&mut shards).ok()?;
        let mut packet = Vec::with_capacity(META + n);
        for source in [a, b] {
            packet.extend_from_slice(&source.seq.to_le_bytes());
            packet.extend_from_slice(&(source.body.len() as u16).to_le_bytes());
        }
        packet.extend_from_slice(&shards[2]);
        Some(packet)
    }

    fn parse(seq: u64, bytes: &[u8]) -> Result<Self, RelayError> {
        if bytes.len() < META + frame::MIN_HEADER || bytes.len() > META + MAX_BODY {
            return Err(RelayError::Malformed);
        }
        let mut reader = Reader(bytes);
        let first = reader.u64()?;
        let first_len = usize::from(reader.u16()?);
        let ids = [first, reader.u64()?];
        let lengths = [first_len, usize::from(reader.u16()?)];
        if ids[0] == 0
            || ids[0] >= ids[1]
            || ids[1] >= seq
            || seq - ids[0] >= 128
            || lengths[0].min(lengths[1]) < frame::MIN_HEADER
            || lengths[0].max(lengths[1]) != reader.0.len()
        {
            return Err(RelayError::Malformed);
        }
        Ok(Self {
            ids,
            lengths,
            parity: reader.0.to_vec(),
        })
    }

    fn recover(self, known: usize, data: &[u8]) -> Result<Vec<u8>, RelayError> {
        if data.len() != self.lengths[known] {
            return Err(RelayError::Malformed);
        }
        let mut present = data.to_vec();
        present.resize(self.parity.len(), 0);
        let mut shards = [None, None, Some(self.parity)];
        shards[known] = Some(present);
        RS.reconstruct_data(&mut shards)
            .map_err(|_| RelayError::Malformed)?;
        let mut body = shards[1 - known].take().ok_or(RelayError::Malformed)?;
        body.truncate(self.lengths[1 - known]);
        Ok(body)
    }
}

#[derive(Default)]
pub(super) struct State {
    sources: VecDeque<Source>,
    due: VecDeque<(u64, Vec<u8>)>,
    originals: VecDeque<(u64, Vec<u8>)>,
    waiting: VecDeque<Repair>,
    #[cfg(test)]
    pub(super) restored: usize,
    #[cfg(test)]
    pub(super) useful: usize,
}

fn keep<T>(queue: &mut VecDeque<T>, value: T, max: usize) {
    if queue.len() == max {
        queue.pop_front();
    }
    queue.push_back(value);
}

impl State {
    fn sent(&mut self, mode: FederationFec, now: u64, seq: u64, body: &[u8]) {
        if body.len() > MAX_BODY || body.len() < frame::MIN_HEADER {
            return;
        }
        self.sources
            .retain(|s| now.saturating_sub(s.at) <= WINDOW_MS);
        let current = Source {
            at: now,
            seq,
            body: body.to_vec(),
        };
        let pair = match mode {
            FederationFec::Large => {
                let partner = self
                    .sources
                    .iter()
                    .rev()
                    .find(|s| now.saturating_sub(s.at) >= LINK_INTERVAL_MS);
                let parity = if frame::over_repeat_budget(body) {
                    partner.and_then(|s| Repair::encode(s, &current))
                } else {
                    None
                };
                keep(&mut self.sources, current, MAX_PENDING);
                parity
            }
            FederationFec::Pair | FederationFec::Spaced => {
                let Some(first) = self.sources.pop_front() else {
                    self.sources.push_back(current);
                    return;
                };
                Repair::encode(&first, &current)
            }
            FederationFec::Off => return,
        };
        if let Some(payload) = pair {
            let delay = if mode == FederationFec::Pair {
                0
            } else {
                LINK_INTERVAL_MS
            };
            keep(
                &mut self.due,
                (now.saturating_add(delay), payload),
                MAX_PENDING,
            );
        }
    }

    // Only verified original FRAME bodies are used as decoding inputs.
    // If neither has arrived, hold a bounded number of parity packets.
    fn receive(
        &mut self,
        seq: u64,
        kind: u8,
        payload: &[u8],
    ) -> Result<Vec<(Vec<u8>, bool)>, RelayError> {
        if kind == KIND {
            keep(&mut self.waiting, Repair::parse(seq, payload)?, MAX_PENDING);
        } else {
            if payload.len() > MAX_BODY {
                return Ok(Vec::new());
            }
            keep(&mut self.originals, (seq, payload.to_vec()), HISTORY);
        }
        let mut repaired = Vec::new();
        for _ in 0..self.waiting.len() {
            let Some(repair) = self.waiting.pop_front() else {
                break;
            };
            let [a, b] = repair
                .ids
                .map(|id| self.originals.iter().rev().find(|(s, _)| *s == id));
            match (a, b) {
                (None, None) => {
                    if seq.saturating_sub(repair.ids[0]) < 128 {
                        self.waiting.push_back(repair);
                    }
                }
                (Some(_), Some(_)) => {}
                (Some((_, body)), None) => repaired.push((repair.recover(0, body)?, true)),
                (None, Some((_, body))) => {
                    repaired.push((repair.recover(1, body)?, true));
                    // The later FRAME may already have hit the missing prefix.
                    repaired.push((body.clone(), false));
                }
            }
        }
        Ok(repaired)
    }
}

impl Federation {
    pub(super) fn repairs(
        &mut self,
        mode: FederationFec,
        now: u64,
        originals: &[ForwardDatagram],
    ) -> Vec<ForwardDatagram> {
        let mut output = Vec::new();
        for position in 0..self.links.len() {
            let link = &mut self.links[position];
            if link.lost {
                continue;
            }
            let state = link.fec.get_or_insert_with(Default::default);
            let mut last = None;
            for d in originals {
                if d.endpoint != link.endpoint || d.bytes.get(29) != Some(&FRAME_KIND) {
                    continue;
                }
                let Some(body) = d
                    .bytes
                    .get(LINK_HEADER..d.bytes.len().saturating_sub(MAC_LEN))
                else {
                    continue;
                };
                // The two immediate copies only differ in envelope sequence
                // and tag. Pairing those together would waste the repair.
                if last == Some(body) {
                    continue;
                }
                last = Some(body);
                if let Ok(seq) = read_u64(&d.bytes, 21) {
                    state.sent(mode, now, seq, body);
                }
            }
            let mut ready = Vec::new();
            while state.due.front().is_some_and(|(due, _)| *due <= now) {
                if let Some((_, body)) = state.due.pop_front() {
                    ready.push(body);
                }
            }
            for body in ready {
                // A very busy link can age a scheduled pair out of the
                // replay window before its send deadline.
                let Ok(first) = read_u64(&body, 0) else {
                    continue;
                };
                if self.links[position].sent.saturating_sub(first) >= 127 {
                    continue;
                }
                if let Ok(d) = self.packet(position, KIND, &body) {
                    output.push(d);
                }
            }
        }
        output
    }

    pub(super) fn accept_fec(
        &mut self,
        pos: usize,
        seq: u64,
        kind: u8,
        payload: &[u8],
        mut ordering: Option<&mut OrderingRoom>,
    ) -> Result<(), RelayError> {
        let Some(state) = self.links[pos].fec.as_mut() else {
            return Ok(());
        };
        let repairs = state.receive(seq, kind, payload)?;
        for (body, _reconstructed) in repairs {
            #[cfg(test)]
            let before = (self.links[pos].inbox_next, self.links[pos].sealed);
            // Recover only ordered content and the seal. A delayed or
            // reconstructed packet never provides a clock or liveness sample.
            self.receive_frame(pos, &body, ordering.as_deref_mut(), None)?;
            #[cfg(test)]
            {
                let link = &mut self.links[pos];
                let advanced = link.inbox_next > before.0 || link.sealed > before.1;
                let state = link.fec.as_mut().unwrap();
                state.restored += usize::from(_reconstructed);
                state.useful += usize::from(advanced && _reconstructed);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> (Source, Source) {
        (
            Source {
                at: 0,
                seq: 1,
                body: Header::default().encode(&[]),
            },
            Source {
                at: 50,
                seq: 2,
                body: Header::default().encode(&vec![0xa3; MAX_BODY - frame::MIN_HEADER]),
            },
        )
    }

    #[test]
    fn restores_either_length_even_if_parity_arrives_first() {
        let (a, b) = sources();
        let repair = Repair::encode(&a, &b).unwrap();
        assert_eq!(repair.len() + LINK_HEADER + MAC_LEN, MAX_DATAGRAM);
        for parity_first in [true, false] {
            for (known, missing) in [(&a, &b), (&b, &a)] {
                let mut rx = State::default();
                let mut packets = [(known.seq, FRAME_KIND, &known.body), (3, KIND, &repair)];
                if parity_first {
                    packets.reverse();
                }
                let mut restored = Vec::new();
                for (id, kind, body) in packets {
                    restored.extend(rx.receive(id, kind, body).unwrap());
                }
                assert_eq!(restored[0], (missing.body.clone(), true));
                if missing.seq == 1 {
                    assert_eq!(restored[1], (b.body.clone(), false));
                }
                assert!(
                    rx.receive(missing.seq, FRAME_KIND, &missing.body)
                        .unwrap()
                        .is_empty()
                );
                assert!(rx.waiting.is_empty());
            }
        }
        let mut rx = State::default();
        for src in [a, b] {
            rx.receive(src.seq, FRAME_KIND, &src.body).unwrap();
        }
        assert!(rx.receive(3, KIND, &repair).unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_lengths_order_and_stale_references() {
        let (a, mut b) = sources();
        let mut packet = Repair::encode(&a, &b).unwrap();
        assert!(Repair::parse(2, &packet).is_err());
        assert!(Repair::parse(129, &packet).is_err());
        assert!(Repair::parse(3, &packet[..packet.len() - 1]).is_err());
        assert!(Repair::parse(3, &packet[..3]).is_err());
        packet[10] = 1;
        assert!(Repair::parse(3, &packet).is_err());
        packet[10] = 2;
        packet[8] = 0;
        assert!(Repair::parse(3, &packet).is_err());
        b.body.push(1);
        assert!(Repair::encode(&a, &b).is_none());
    }

    #[test]
    fn scheduling_and_history_are_bounded() {
        let (a, b) = sources();
        for (mode, delay) in [
            (FederationFec::Pair, 0),
            (FederationFec::Spaced, 50),
            (FederationFec::Large, 50),
        ] {
            let mut tx = State::default();
            tx.sent(mode, 0, 1, &a.body);
            tx.sent(mode, 50, 2, &b.body);
            assert_eq!(tx.due.pop_front().unwrap().0, 50 + delay);
            assert!(tx.due.is_empty());
        }
        let mut state = State::default();
        for seq in 1..=90 {
            state.sent(FederationFec::Large, seq, seq, &a.body);
            state.receive(seq, FRAME_KIND, &a.body).unwrap();
        }
        assert!(state.due.is_empty());
        assert_eq!(state.sources.len(), MAX_PENDING);
        assert_eq!(state.originals.len(), HISTORY);
        for seq in 91..=110 {
            let repair = Repair::encode(&a, &b).unwrap();
            assert!(state.receive(seq, KIND, &repair).unwrap().is_empty());
        }
        assert_eq!(state.waiting.len(), MAX_PENDING);
        state.receive(129, FRAME_KIND, &a.body).unwrap();
        assert!(state.waiting.is_empty());
    }
}
