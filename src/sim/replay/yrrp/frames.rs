//! The frame stream: per recorded frame its checksum, some tagged blocks and
//! the orders the game carried out in it.
//!
//! A record is a varint of twice the frame's distance from the previous record
//! plus one if a checksum follows, the checksum's low 16 bits, a varint order
//! count, blocks of varint tag, varint length and bytes up to tag 0, then the
//! orders. A single zero byte ends the stream.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use super::{End, RecordingError, Result};
use crate::sim::command::{CommandRecord, event_body_len};

/// More than nine hours at the original's fastest speed.
const MAX_FRAMES: u32 = 1 << 21;
/// The longest match seen so far holds 70 thousand.
const MAX_EVENTS: usize = 1 << 18;
const MAX_EVENTS_PER_FRAME: u32 = 128 * 128;
const MAX_BLOCK: usize = 1 << 20;
const MAX_TRIGGERS_PER_FRAME: usize = 4096;
const MAX_TRIGGERS: usize = 1 << 16;
const MAX_DROPPED_PER_FRAME: usize = 32;
const MAX_DROPPED: usize = 1024;
const MAX_SPEED: u8 = 6;

const LAST_ORIGINAL_EVENT: u8 = 0x2e;
const FRAME_INFO: u8 = 0x1c;
/// FRAMEINFO is stored as its command count, delay and check result.
const FRAME_INFO_LEN: usize = 4;
/// The client's own events, past the original's last one.
const RESPONSE_TIME_2: u8 = 0x30;
const CHAT_FINGERPRINT: u8 = 0x31;
const LOW_LAG_SWITCH: u8 = 0x32;

const BLOCK_END: u32 = 0;
const BLOCK_SPEED: u32 = 4;
const BLOCK_TRIGGERS: u32 = 5;
const BLOCK_DROPPED: u32 = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedEvent {
    /// An original event. Its house is a position in
    /// [`RecordedSettings::players`](super::RecordedSettings::players), and the
    /// objects it names carry the original game's IDs.
    Order(CommandRecord),
    /// A chat message's fingerprint. It is no order, but the game draws this
    /// many random numbers for it, in turn with the orders around it.
    ChatFingerprint { house: u8, draws: u8 },
}

/// A player the recorder's game removed itself, without an order: one lost
/// while loading, or who left a tournament match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DroppedHouse {
    pub house: u32,
    pub flagged_frame: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordedFrame {
    pub frame: u32,
    /// Low 16 bits of the game's checksum, taken before the frame's orders.
    pub checksum: Option<u16>,
    /// A new speed setting, 0 (fastest) to 6.
    pub speed: Option<u8>,
    /// In the order the game carried them out.
    pub events: Vec<RecordedEvent>,
    pub dropped: Vec<DroppedHouse>,
    /// Objects whose selection sprang a map trigger.
    pub selection_triggers: Vec<u32>,
}

/// Why a record could not be read.
enum Stop {
    /// The bytes ran out.
    End,
    Error(RecordingError),
}

impl From<RecordingError> for Stop {
    fn from(error: RecordingError) -> Self {
        Self::Error(error)
    }
}

/// How much a recording's frames may still hold together.
struct Room {
    events: usize,
    triggers: usize,
    dropped: usize,
}

impl Room {
    fn take(&mut self, frame: &RecordedFrame) -> Result<()> {
        for (part, limit, room, used) in [
            (
                "order list",
                MAX_EVENTS,
                &mut self.events,
                frame.events.len(),
            ),
            (
                "list of selected triggers",
                MAX_TRIGGERS,
                &mut self.triggers,
                frame.selection_triggers.len(),
            ),
            (
                "list of dropped players",
                MAX_DROPPED,
                &mut self.dropped,
                frame.dropped.len(),
            ),
        ] {
            *room = room
                .checked_sub(used)
                .ok_or(RecordingError::TooLarge { part, limit })?;
        }
        Ok(())
    }
}

/// The whole frames in `stream`, and where its end mark was. Bytes that run
/// out leave the last whole frame; the caller knows if that is right.
pub(super) fn read(stream: &[u8]) -> Result<(Vec<RecordedFrame>, End)> {
    let mut cursor = Cursor(stream);
    let mut frames: Vec<RecordedFrame> = Vec::new();
    let mut room = Room {
        events: MAX_EVENTS,
        triggers: MAX_TRIGGERS,
        dropped: MAX_DROPPED,
    };
    loop {
        // The first record's distance counts from frame -1.
        let next = frames.last().map_or(0, |last| last.frame + 1);
        match frame(&mut cursor, next) {
            Ok(Some(frame)) => {
                room.take(&frame)?;
                frames.push(frame);
            }
            Ok(None) if cursor.0.is_empty() => return Ok((frames, End::Exact)),
            Ok(None) => return Ok((frames, End::Early)),
            Err(Stop::End) => return Ok((frames, End::Missing)),
            Err(Stop::Error(error)) => return Err(error),
        }
    }
}

/// One record, or `None` at the end mark. `next` is the lowest frame it can
/// hold.
fn frame(cursor: &mut Cursor<'_>, next: u32) -> std::result::Result<Option<RecordedFrame>, Stop> {
    let head = cursor.varint(next)?;
    if head == 0 {
        return Ok(None);
    }
    let damaged = |frame, what| RecordingError::DamagedFrame { frame, what };
    let skipped = (head >> 1)
        .checked_sub(1)
        .ok_or(damaged(next, "frame number"))?;
    let number = next
        .checked_add(skipped)
        .filter(|&frame| frame < MAX_FRAMES)
        .ok_or(RecordingError::TooLarge {
            part: "frame number",
            limit: MAX_FRAMES as usize,
        })?;
    let mut record = RecordedFrame {
        frame: number,
        ..RecordedFrame::default()
    };
    if head & 1 != 0 {
        record.checksum = Some(u16::from_le_bytes(cursor.array()?));
    }
    let count = cursor.varint(number)?;
    if count > MAX_EVENTS_PER_FRAME {
        return Err(damaged(number, "order count").into());
    }
    blocks(cursor, &mut record)?;
    for _ in 0..count {
        if let Some(event) = event(cursor, number)? {
            record.events.push(event);
        }
    }
    Ok(Some(record))
}

/// The blocks that change the match. The camera, selections, chat, score
/// samples and any later kind are passed over by their length.
fn blocks(cursor: &mut Cursor<'_>, record: &mut RecordedFrame) -> std::result::Result<(), Stop> {
    let frame = record.frame;
    let mut seen = [false; 3];
    loop {
        let tag = cursor.varint(frame)?;
        if tag == BLOCK_END {
            return Ok(());
        }
        let len = cursor.varint(frame)? as usize;
        if len > MAX_BLOCK {
            return Err(RecordingError::DamagedFrame {
                frame,
                what: "block length",
            }
            .into());
        }
        let mut block = Cursor(cursor.take(len)?);
        let [speed, triggers, dropped] = &mut seen;
        let (seen, read) = match tag {
            BLOCK_SPEED => (speed, block.speed(&mut record.speed)),
            BLOCK_TRIGGERS => (triggers, block.ids(frame, &mut record.selection_triggers)),
            BLOCK_DROPPED => (dropped, block.dropped(frame, &mut record.dropped)),
            _ => continue,
        };
        let repeated = std::mem::replace(seen, true);
        // A block's own bytes running out is damage, not the file's end.
        if read.is_err() || repeated || !block.0.is_empty() {
            return Err(RecordingError::DamagedFrame {
                frame,
                what: "block",
            }
            .into());
        }
    }
}

/// One event, or `None` for those that only run the network session: the
/// recorded frame numbers already hold their effect.
fn event(cursor: &mut Cursor<'_>, frame: u32) -> std::result::Result<Option<RecordedEvent>, Stop> {
    let [opcode, house] = cursor.array()?;
    let raw = cursor.varint(frame)?;
    // The frame the order was issued for, as a zigzag distance from this one.
    let issued = (raw >> 1) as i32 ^ -((raw & 1) as i32);
    let len = match opcode {
        FRAME_INFO => FRAME_INFO_LEN,
        RESPONSE_TIME_2 => 2,
        CHAT_FINGERPRINT => 16,
        // The low-lag mode's switch frame and ordering house.
        LOW_LAG_SWITCH => 5,
        ..=LAST_ORIGINAL_EVENT => event_body_len(opcode).map_or(0, usize::from),
        _ => return Err(RecordingError::UnknownOrder { frame, opcode }.into()),
    };
    let payload = cursor.take(len)?;
    Ok(match opcode {
        // EMPTY, FRAMESYNC, MESSAGE, RESPONSE_TIME, FRAMEINFO, TIMING,
        // PROCESS_TIME, LATENCYFUDGE, MEGAFRAMEINFO and PACKETTIMING only
        // serve the network's pace, as do the client's own two.
        0x00 | 0x19 | 0x1a | 0x1b | FRAME_INFO | 0x20 | 0x21 | 0x24 | 0x25 | 0x26
        | RESPONSE_TIME_2 | LOW_LAG_SWITCH => None,
        // ADDPLAYER, PAGEUSER, ABOUTTOEXIT, FALLBACKHOST and ADDRESSCHANGE
        // manage the session (Execute 0x004C6CB0): none touches the match, and
        // an exit that follows is recorded as its own event. ADDRESSCHANGE
        // carries a player's network address, which must not be kept.
        0x1f | 0x22 | 0x27 | 0x28 | 0x29 => None,
        CHAT_FINGERPRINT => Some(RecordedEvent::ChatFingerprint {
            house,
            draws: payload.first().map_or(1, |byte| (byte & 3) + 1),
        }),
        _ => {
            // The record keeps its house in a signed byte.
            let record = (house <= i8::MAX as u8)
                .then(|| {
                    let issued = (frame as i32).wrapping_add(issued);
                    CommandRecord::encode(opcode, i32::from(house), issued, payload).ok()
                })
                .flatten()
                .ok_or(RecordingError::DamagedFrame {
                    frame,
                    what: "order",
                })?;
            Some(RecordedEvent::Order(record))
        }
    })
}

/// The bytes still to read.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> std::result::Result<&'a [u8], Stop> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(Stop::End)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> std::result::Result<[u8; N], Stop> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(Stop::End)?;
        self.0 = rest;
        Ok(*taken)
    }

    /// Unsigned LEB128, at most 32 bits.
    fn varint(&mut self, frame: u32) -> std::result::Result<u32, Stop> {
        let mut value = 0u64;
        for shift in (0..35).step_by(7) {
            let [byte] = self.array()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                if let Ok(value) = u32::try_from(value) {
                    return Ok(value);
                }
                break;
            }
        }
        Err(RecordingError::DamagedFrame {
            frame,
            what: "number",
        }
        .into())
    }

    fn speed(&mut self, speed: &mut Option<u8>) -> std::result::Result<(), Stop> {
        let [value] = self.array()?;
        if value > MAX_SPEED {
            return Err(Stop::End);
        }
        *speed = Some(value);
        Ok(())
    }

    fn ids(&mut self, frame: u32, ids: &mut Vec<u32>) -> std::result::Result<(), Stop> {
        for _ in 0..self.count(frame, MAX_TRIGGERS_PER_FRAME)? {
            ids.push(self.varint(frame)?);
        }
        Ok(())
    }

    fn dropped(
        &mut self,
        frame: u32,
        houses: &mut Vec<DroppedHouse>,
    ) -> std::result::Result<(), Stop> {
        for _ in 0..self.count(frame, MAX_DROPPED_PER_FRAME)? {
            houses.push(DroppedHouse {
                house: self.varint(frame)?,
                flagged_frame: self.varint(frame)?,
            });
        }
        Ok(())
    }

    /// A list's length, which is never zero.
    fn count(&mut self, frame: u32, limit: usize) -> std::result::Result<usize, Stop> {
        let count = self.varint(frame)? as usize;
        if count == 0 || count > limit {
            return Err(Stop::End);
        }
        Ok(count)
    }
}
