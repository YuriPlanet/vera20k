//! Stateless, byte-preserving transforms of a single opaque ordering batch.
//! Match the byte layouts in src/net/event_packet.rs and src/sim/command.rs.
//! The relay never resolves an object, sorts a selection or shares a dictionary
//! between packets. A failed match simply leaves the original bytes on the wire.

use super::{ORDERING_BATCH_CAPACITY, Reader, RelayError, read_u32};
use crate::varint;

const MISSION: u8 = 0x04;
const TOGETHER: u8 = 0x36;
const OBJECT: u8 = 0x34;
const CELL: u8 = 0x0b;
const MOVE: u8 = 2;
const ATTACK: u8 = 1;

// High six bits describe the common fields. Low two describe the actor list.
const LITERAL: u8 = 0;
const MOVE_CELL: u8 = 4;
const ATTACK_OBJECT: u8 = 8;
const SHARED_DESTINATION: u8 = 12;
const PER_ACTOR_DESTINATION: u8 = 16;
const ID_MASK: u8 = 3;
const ABSOLUTE: u8 = 0;
const DELTAS: u8 = 1;
const STRIDE: u8 = 2;

fn difference(a: u32, b: u32) -> u64 {
    let d = i64::from(b) - i64::from(a);
    ((d << 1) ^ (d >> 63)) as u64
}

// Prefer absolute values on ties. Even a decreasing or repeated list may
// have a useful stride. Arithmetic must span the full difference of two u32s.
fn write_ids(ids: &[u32], out: &mut Vec<u8>) -> u8 {
    let first = u64::from(ids[0]);
    let mut absolute = 0;
    let mut deltas = 0;
    let mut stride = None;
    for (i, pair) in ids.windows(2).enumerate() {
        let d = difference(pair[0], pair[1]);
        absolute += varint::encoded_len(u64::from(pair[1]));
        deltas += varint::encoded_len(d);
        if i == 0 {
            stride = Some(d);
        } else if stride != Some(d) {
            stride = None;
        }
    }
    varint::write(first, out);
    if let Some(d) = stride
        && varint::encoded_len(d) < absolute.min(deltas)
    {
        varint::write(d, out);
        STRIDE
    } else if deltas < absolute {
        for pair in ids.windows(2) {
            varint::write(difference(pair[0], pair[1]), out);
        }
        DELTAS
    } else {
        for &id in &ids[1..] {
            varint::write(u64::from(id), out);
        }
        ABSOLUTE
    }
}

fn mission(raw: &[u8], out: &mut Vec<u8>) -> Option<u8> {
    let (first, rest) = raw.split_first_chunk::<25>()?;
    let count = usize::from(first[1]);
    let (tokens, trailing) = rest.as_chunks::<5>();
    // A zero count references a native cache slot. Leave it and mixed runs alone.
    if count != tokens.len() + 1 || !trailing.is_empty() || first[6] != OBJECT {
        return None;
    }
    let mut ids = Vec::with_capacity(count);
    ids.push(read_u32(first, 2).ok()?);
    for token in tokens {
        if token[4] != OBJECT {
            return None;
        }
        ids.push(read_u32(token, 0).ok()?);
    }
    // Only elide the slot, auxiliary token and planning flag on an exact
    // match. A null auxiliary still contains the first actor's value.
    let standard = first[8] == 0 && first[19..23] == first[2..6] && first[23..] == [0, 0];
    let form = if standard && first[7] == MOVE && first[9..14] == [0; 5] && first[18] == CELL {
        varint::write(u64::from(read_u32(first, 14).ok()?), out);
        MOVE_CELL
    } else if standard && first[7] == ATTACK && first[13] == OBJECT && first[14..19] == [0; 5] {
        varint::write(u64::from(read_u32(first, 9).ok()?), out);
        ATTACK_OBJECT
    } else {
        out.extend_from_slice(&first[7..]);
        LITERAL
    };
    out[1] = first[1];
    Some(form | write_ids(&ids, out))
}

fn together(raw: &[u8], out: &mut Vec<u8>) -> Option<u8> {
    let (records, trailing) = raw.as_chunks::<13>();
    let first = records.first()?;
    if !trailing.is_empty() {
        return None;
    }
    let mut ids = Vec::with_capacity(records.len());
    let mut shared = true;
    for record in records {
        if record[0] != TOGETHER || record[5..9] != first[5..9] {
            return None;
        }
        shared &= record[9..] == first[9..];
        ids.push(read_u32(record, 1).ok()?);
    }
    out[1] = ids.len() as u8;
    varint::write(u64::from(read_u32(first, 5).ok()?), out);
    let form = if shared {
        out.extend_from_slice(&first[9..]);
        SHARED_DESTINATION
    } else {
        for record in records {
            out.extend_from_slice(&record[9..]);
        }
        PER_ACTOR_DESTINATION
    };
    Some(form | write_ids(&ids, out))
}

pub(super) fn encode(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() > ORDERING_BATCH_CAPACITY {
        return None;
    }
    let encode_fields = match *raw.first()? {
        MISSION => mission,
        TOGETHER => together,
        _ => return None,
    };
    let mut out = vec![0, 0];
    out[0] = encode_fields(raw, &mut out)?;
    (out.len() < raw.len()).then_some(out)
}

/// Validate the tag and expansion bound before allocating. Also used for
/// classifying locally encoded FRAMEs for optional large-batch FEC.
pub(super) fn original_len(bytes: &[u8]) -> Result<usize, RelayError> {
    let &[tag, n, ..] = bytes else {
        return Err(RelayError::Malformed);
    };
    let count = usize::from(n);
    let len = match tag & !ID_MASK {
        LITERAL | MOVE_CELL | ATTACK_OBJECT => 20 + 5 * count,
        SHARED_DESTINATION | PER_ACTOR_DESTINATION => 13 * count,
        _ => return Err(RelayError::Malformed),
    };
    if count == 0
        || tag & ID_MASK == 3
        || (tag & ID_MASK == STRIDE && count < 2)
        || len > ORDERING_BATCH_CAPACITY
        || bytes.len() >= len
    {
        return Err(RelayError::Malformed);
    }
    Ok(len)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<u8>, RelayError> {
    let len = original_len(bytes)?;
    let mut input = Reader(bytes);
    let tag = input.u8()?;
    let count = input.u8()?;
    let form = tag & !ID_MASK;
    let mode = tag & ID_MASK;
    let mut out = Vec::with_capacity(len);
    let literal = if form == LITERAL {
        input.take(18)?
    } else {
        &[]
    };
    let value = if form == LITERAL {
        [0; 4]
    } else {
        input.varint_u32()?.to_le_bytes()
    };
    let destinations = match form {
        SHARED_DESTINATION => input.take(4)?,
        PER_ACTOR_DESTINATION => input.take(4 * usize::from(count))?,
        _ => &[],
    };
    let mut id = 0;
    let mut step = 0;
    for i in 0..count {
        if i == 0 || mode == ABSOLUTE {
            id = input.varint_u32()?;
        } else {
            if mode == DELTAS || i == 1 {
                let d = input.varint()?;
                if d > 2 * u64::from(u32::MAX) {
                    return Err(RelayError::Malformed);
                }
                step = ((d >> 1) as i64) ^ -((d & 1) as i64);
            }
            id = u32::try_from(i64::from(id) + step).map_err(|_| RelayError::Malformed)?;
        }
        let actor = id.to_le_bytes();
        if !destinations.is_empty() {
            let at = if form == SHARED_DESTINATION {
                0
            } else {
                4 * usize::from(i)
            };
            out.push(TOGETHER);
            out.extend(actor);
            out.extend(value);
            out.extend_from_slice(destinations.get(at..at + 4).ok_or(RelayError::Malformed)?);
        } else if i > 0 {
            out.extend(actor);
            out.push(OBJECT);
        } else {
            out.extend([MISSION, count]);
            out.extend(actor);
            out.push(OBJECT);
            if form == LITERAL {
                out.extend_from_slice(literal);
                continue;
            }
            if form == MOVE_CELL {
                out.extend([MOVE, 0, 0, 0, 0, 0, 0]);
                out.extend(value);
                out.push(CELL);
            } else {
                out.extend([ATTACK, 0]);
                out.extend(value);
                out.extend([OBJECT, 0, 0, 0, 0, 0]);
            }
            out.extend(actor);
            out.extend([0, 0]);
        }
    }
    if !input.is_empty() || out.len() != len {
        return Err(RelayError::Malformed);
    }
    Ok(out)
}
