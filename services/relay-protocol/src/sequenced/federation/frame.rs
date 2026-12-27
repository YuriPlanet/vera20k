//! VF3L/VF4L FRAME bodies. The authenticated envelope is unchanged.
//! The compact header suffices once both ends are sealing. Never delta-code
//! against an earlier datagram: losing a heartbeat must not lose a baseline.
use super::*;
use crate::varint;

// flags, count, then six independently decodable, canonical integers.
pub(super) const MIN_HEADER: usize = 2 + 6;
const SETUP: u8 = 8;
const SELECTIVE: u8 = 16;
const SETUP_LEN: usize = 44;
const ACK_LEN: usize = 8;
pub(super) const MAX_HEADER: usize = 2 + 4 * varint::MAX_LEN + 2 * 5 + SETUP_LEN + ACK_LEN;
const _: () = assert!(
    LINK_HEADER + MAX_HEADER + ENTRY_HEADER + ORDERING_BATCH_CAPACITY + MAC_LEN <= MAX_DATAGRAM
);

#[derive(Default, Debug, PartialEq)]
pub(super) struct Setup {
    pub ready: u32,
    pub start_at: u64,
    pub agreement: [u8; 32],
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Header {
    pub flags: u8,
    pub ack: u64,
    pub first: u64,
    pub sealed: u32,
    pub sent: u64,
    pub echo: u64,
    pub hold: u32,
    pub count: u8,
    pub setup: Option<Setup>,
    pub sack: u64,
}

impl Header {
    fn wire_flags(&self) -> u8 {
        self.flags
            | if self.setup.is_some() { SETUP } else { 0 }
            | if self.sack != 0 { SELECTIVE } else { 0 }
    }

    fn numbers(&self) -> [u64; 6] {
        [
            self.ack,
            self.first,
            self.sealed.into(),
            self.sent,
            self.echo,
            self.hold.into(),
        ]
    }

    pub fn len(&self) -> usize {
        2 + self
            .numbers()
            .into_iter()
            .map(varint::encoded_len)
            .sum::<usize>()
            + usize::from(self.setup.is_some()) * SETUP_LEN
            + usize::from(self.sack != 0) * ACK_LEN
    }

    pub fn encode(&self, entries: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.len() + entries.len());
        bytes.push(self.wire_flags());
        bytes.push(self.count);
        for n in self.numbers() {
            varint::write(n, &mut bytes);
        }
        if let Some(setup) = &self.setup {
            bytes.extend_from_slice(&setup.ready.to_le_bytes());
            bytes.extend_from_slice(&setup.start_at.to_le_bytes());
            bytes.extend_from_slice(&setup.agreement);
        }
        if self.sack != 0 {
            bytes.extend_from_slice(&self.sack.to_le_bytes());
        }
        bytes.extend_from_slice(entries);
        bytes
    }

    #[cfg(test)]
    pub fn read(bytes: &[u8], marked: bool) -> Result<Self, RelayError> {
        Self::split(bytes, marked).map(|(header, _)| header)
    }

    /// Keep the checked cursor at the first entry. The receiver never
    /// reconstructs a byte offset from the decoded header.
    pub(super) fn split(bytes: &[u8], marked: bool) -> Result<(Self, Reader<'_>), RelayError> {
        let mut reader = Reader(bytes);
        let wire = reader.u8()?;
        let flags = wire & !(SETUP | SELECTIVE);
        let allowed = if marked {
            CANCEL_START | MATCH_FAILED | MATCH_STARTED
        } else {
            CANCEL_START
        };
        if flags & !(allowed | REQUEST_REFRESH) != 0
            || bytes.len() < MIN_HEADER
            || bytes.len() > MAX_DATAGRAM - LINK_HEADER - MAC_LEN
        {
            return Err(RelayError::Malformed);
        }
        let mut header = Self {
            flags,
            count: reader.u8()?,
            ack: reader.varint()?,
            first: reader.varint()?,
            sealed: reader.varint_u32()?,
            sent: reader.varint()?,
            echo: reader.varint()?,
            hold: reader.varint_u32()?,
            ..Self::default()
        };
        if wire & SETUP != 0 {
            header.setup = Some(Setup {
                ready: reader.u32()?,
                start_at: reader.u64()?,
                agreement: field(reader.take(32)?, 0)?,
            });
        }
        if wire & SELECTIVE != 0 {
            header.sack = reader.u64()?;
            if header.sack == 0 {
                return Err(RelayError::Malformed);
            }
        }
        Ok((header, reader))
    }
}

// The length's high bit is reserved for ordinary nonempty ordering batches.
// The remaining bits always count bytes on the link, never expanded bytes.
const COMPRESSED: u16 = 1 << 15;

/// Keep the scheduling weight even when the encoded contribution is tiny.
/// Retries, other destinations and repeats reuse exactly the same bytes.
pub(super) struct Contribution {
    pub frame: u32,
    pub original_len: usize,
    pub wire: Vec<u8>,
}

impl Contribution {
    pub fn new(frame: u32, source: u8, batch: u64, raw: &[u8]) -> Self {
        let compact = if source < MAX_PEERS && batch != 0 {
            commands::encode(raw)
        } else {
            None
        };
        let (flag, data) = match &compact {
            Some(bytes) => (COMPRESSED, bytes.as_slice()),
            None => (0, raw),
        };
        let mut wire = Vec::with_capacity(ENTRY_HEADER + data.len());
        wire.extend(frame.to_le_bytes());
        wire.push(source);
        wire.extend(batch.to_le_bytes());
        wire.extend((flag | data.len() as u16).to_le_bytes());
        wire.extend_from_slice(data);
        Self {
            frame,
            original_len: ENTRY_HEADER + raw.len(),
            wire,
        }
    }
}

pub(super) struct Entry<'a> {
    pub frame: u32,
    pub source: u8,
    pub batch: u64,
    pub data: std::borrow::Cow<'a, [u8]>,
}

fn read_body<'a>(input: &mut Reader<'a>) -> Result<(bool, &'a [u8]), RelayError> {
    let len = input.u16()?;
    Ok((
        len & COMPRESSED != 0,
        input.take(usize::from(len & !COMPRESSED))?,
    ))
}

// Every compressed record has at least a tag, count, common field and ID.
// Even a full datagram of the smallest encodings fits the expansion limit.
// Uncompressed entries can only lower this worst-case expansion ratio.
const MAX_EXPANDED: usize = 16 * 1024;
const _: () =
    assert!(FRAME_ENTRY_BYTES * ORDERING_BATCH_CAPACITY <= MAX_EXPANDED * (ENTRY_HEADER + 4));

pub(super) fn read_entries(
    mut input: Reader<'_>,
    count: u8,
    sources: u32,
    from_coordinator: bool,
) -> Result<Vec<Entry<'_>>, RelayError> {
    use std::borrow::Cow;
    if usize::from(count) * ENTRY_HEADER > input.0.len() {
        return Err(RelayError::Malformed);
    }
    let mut entries = Vec::with_capacity(usize::from(count));
    let mut remaining = MAX_EXPANDED;
    for _ in 0..count {
        let frame = input.u32()?;
        let source = input.u8()?;
        let batch = input.u64()?;
        let (compressed, bytes) = read_body(&mut input)?;
        if frame == 0 {
            return Err(RelayError::Malformed);
        }
        if source == CONTROL_SOURCE && from_coordinator {
            let expected = match batch {
                RATE_BATCH => RATE_TAIL,
                DESYNC_BATCH => DESYNC_TAIL,
                _ => return Err(RelayError::Malformed),
            };
            if compressed || bytes.len() != expected {
                return Err(RelayError::Malformed);
            }
        } else if source >= MAX_PEERS || sources & (1 << source) == 0 {
            return Err(RelayError::Malformed);
        } else if batch == 0 {
            // A departure is empty, or carries 1 when silence ended it.
            if compressed || !matches!(bytes, [] | [1]) {
                return Err(RelayError::Malformed);
            }
        } else if bytes.is_empty() || bytes.len() > ORDERING_BATCH_CAPACITY {
            return Err(RelayError::Malformed);
        }
        let data = if compressed {
            Cow::Owned(commands::decode(bytes)?)
        } else {
            Cow::Borrowed(bytes)
        };
        remaining = remaining
            .checked_sub(data.len())
            .ok_or(RelayError::Malformed)?;
        entries.push(Entry {
            frame,
            source,
            batch,
            data,
        });
    }
    if !input.is_empty() {
        return Err(RelayError::Malformed);
    }
    Ok(entries)
}

/// Large FEC follows the same logical threshold as repeats. Its parity
/// still covers the actual (possibly compressed) body.
#[cfg(feature = "federation-fec")]
pub(super) fn over_repeat_budget(body: &[u8]) -> bool {
    let Ok((header, mut input)) = Header::split(body, true) else {
        return false;
    };
    let mut total = input.0.len();
    if total > PIGGYBACK_BYTES {
        return true;
    }
    for _ in 0..header.count {
        if input.take(ENTRY_HEADER - 2).is_err() {
            return false;
        }
        let Ok((compressed, bytes)) = read_body(&mut input) else {
            return false;
        };
        if compressed {
            let Ok(len) = commands::original_len(bytes) else {
                return false;
            };
            total += len - bytes.len();
        }
    }
    total > PIGGYBACK_BYTES
}

/// Bit zero describes the contribution immediately AFTER the missing one.
/// A selective ACK never retires an outbox entry.
#[derive(Clone, Copy, Default)]
pub(super) struct Receipts {
    pub next: u64,
    pub bits: u64,
}

impl Receipts {
    pub fn includes(self, cursor: u64) -> bool {
        let distance = cursor.saturating_sub(self.next);
        (1..=64).contains(&distance) && self.bits & (1 << (distance - 1)) != 0
    }

    pub fn acknowledge(&mut self, next: u64, bits: u64, sent: u64) -> Result<(), RelayError> {
        let span = u64::from(64 - bits.leading_zeros());
        if next > sent || (bits != 0 && span >= sent - next) {
            return Err(RelayError::Malformed);
        }
        if next >= self.next {
            let shift = (next - self.next).min(64) as u32;
            self.bits = self.bits.checked_shr(shift).unwrap_or(0) | bits;
            self.next = next;
        }
        Ok(())
    }
}

impl Link {
    pub(super) fn selective(&self) -> u64 {
        let mut bits = 0;
        for (&first, span) in &self.pending_frames {
            let distance = first.saturating_sub(self.inbox_next);
            if distance > 64 {
                break;
            }
            if distance == 0 {
                continue;
            }
            let start = distance - 1;
            let len = (span.end - first).min(64 - start);
            if len != 0 {
                bits |= (u64::MAX >> (64 - len)) << start;
            }
        }
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_header_sizes_and_all_truncated_prefixes() {
        for (setup, sack, len) in [(false, 0, 10), (false, 1, 18), (true, 0, 54), (true, 9, 62)] {
            let frame = Header {
                flags: MATCH_STARTED,
                ack: 3,
                first: 12,
                sealed: 23,
                sent: 234,
                echo: 456,
                hold: 15,
                count: 0,
                setup: setup.then_some(Setup {
                    start_at: 4,
                    ready: 1,
                    agreement: [6; 32],
                }),
                sack,
            };
            let mut bytes = frame.encode(&[]);
            assert_eq!(bytes.len(), len);
            assert_eq!(Header::read(&bytes, true).unwrap(), frame);
            assert!(Header::read(&bytes, false).is_err());
            for n in 0..len {
                assert!(Header::read(&bytes[..n], true).is_err());
            }
            bytes[0] |= 128;
            assert!(Header::read(&bytes, true).is_err());
        }
    }

    #[test]
    fn frame_integers_use_the_full_domain_and_refuse_overlong_fields() {
        let frame = Header {
            ack: u64::MAX,
            first: u64::MAX,
            sealed: u32::MAX,
            sent: u64::MAX,
            echo: u64::MAX,
            hold: u32::MAX,
            sack: u64::MAX,
            setup: Some(Setup::default()),
            ..Header::default()
        };
        let bytes = frame.encode(&[]);
        assert_eq!(bytes.len(), MAX_HEADER);
        assert_eq!(Header::read(&bytes, false).unwrap(), frame);
        assert_eq!(Header::default().len(), MIN_HEADER);
        let mut bad = vec![0; MIN_HEADER + 1];
        bad[2] = 128;
        assert!(Header::read(&bad, false).is_err());
    }

    #[test]
    fn receipts_rebase_without_retiring_or_acknowledging_unsent_entries() {
        let mut r = Receipts::default();
        r.acknowledge(2, 1 << 63 | 3, 67).unwrap();
        assert!(r.includes(66) && r.includes(3) && r.includes(4));
        assert!(!r.includes(2) && !r.includes(67));
        r.acknowledge(5, 0, 67).unwrap();
        r.acknowledge(2, 0xff, 67).unwrap();
        assert!(r.includes(66));
        assert_eq!(r.bits, 1 << 60);
        assert!(r.acknowledge(5, 1 << 61, 67).is_err());
        assert!(r.acknowledge(68, 0, 67).is_err());
        assert_eq!(r.next, 5);
        r.acknowledge(72, 0, 72).unwrap();
        assert_eq!(r.bits, 0);
    }
}
