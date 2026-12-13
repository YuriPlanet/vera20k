//! Large Planning Mode clicks use a bounded list of actors with one shared
//! order. A transport may stamp successive packets with different frames.
//! Keep the click's original frame inside the body for waypoint sharing,
//! while only the outer header schedules the command and identifies its sender.

use super::{
    ABSTRACT_OBJECT_TARGET_KIND, COMMAND_RECORD_PAYLOAD_LEN, Command, CommandEnvelope,
    CommandRecord, MEGAMISSION_ACTION_OFFSET, MEGAMISSION_AUXILIARY_KIND_OFFSET,
    MEGAMISSION_AUXILIARY_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_OWNED_PAYLOAD_LEN,
    MEGAMISSION_PLANNING_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET, NULL_TARGET_KIND,
};

pub const OPCODE: u8 = 0x37;
const CONNECT: u8 = 0x2a;
const TEMPLATE: usize = 6;
const ACTORS: usize = TEMPLATE + MEGAMISSION_OWNED_PAYLOAD_LEN - MEGAMISSION_ACTION_OFFSET;
const EXPLICIT: usize = (COMMAND_RECORD_PAYLOAD_LEN - ACTORS) / 4;

fn template(record: &CommandRecord) -> Option<&[u8]> {
    let p = record.payload();
    if p[MEGAMISSION_SOURCE_KIND_OFFSET] != ABSTRACT_OBJECT_TARGET_KIND {
        return None;
    }
    let end = match record.opcode() {
        MEGAMISSION_OPCODE if p[MEGAMISSION_PLANNING_OFFSET] == 1 => {
            // A null auxiliary stores a copy of the source id.
            if p[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND {
                MEGAMISSION_AUXILIARY_VALUE_OFFSET
            } else {
                MEGAMISSION_OWNED_PAYLOAD_LEN
            }
        }
        CONNECT => 10,
        _ => return None,
    };
    Some(&p[MEGAMISSION_ACTION_OFFSET..end])
}

fn actor(command: &CommandEnvelope, first: &CommandRecord) -> Option<i32> {
    let Command::SynchronizedRecord { record } = &command.payload else {
        return None;
    };
    if record.opcode() != first.opcode()
        || record.house_id() != first.house_id()
        || record.frame_stamp() != first.frame_stamp()
        || template(record)? != template(first)?
    {
        return None;
    }
    let id = i32::from_le_bytes(record.payload_field::<0, 4>());
    (id >= 0).then_some(id)
}

/// Preserve encounter order, including interleaved direct commands. Only
/// consecutive actors with identical orders can share a record.
pub fn pack(commands: Vec<CommandEnvelope>) -> Vec<CommandEnvelope> {
    let mut result = Vec::new();
    let mut rest = commands.into_iter();
    while let Some(first) = rest.next() {
        let Command::SynchronizedRecord { record } = &first.payload else {
            result.push(first);
            continue;
        };
        let Some(id) = actor(&first, record) else {
            result.push(first);
            continue;
        };
        let mut body = [0; COMMAND_RECORD_PAYLOAD_LEN];
        body[..4].copy_from_slice(&record.frame_stamp().to_le_bytes());
        body[4] = record.opcode();
        let data = template(record).expect("checked planning template");
        body[TEMPLATE..TEMPLATE + data.len()].copy_from_slice(data);
        body[ACTORS..ACTORS + 4].copy_from_slice(&id.to_le_bytes());
        let mut count = 1usize;
        let mut last = id;
        let mut stride = None;
        let mut regular = true;
        for next in rest.as_slice().iter().take(u8::MAX as usize - 1) {
            if next.execute_tick != first.execute_tick {
                break;
            }
            let Some(next) = actor(next, record) else {
                break;
            };
            let delta = next - last;
            regular &= *stride.get_or_insert(delta) == delta && delta != 0;
            if count < EXPLICIT {
                let at = ACTORS + count * 4;
                body[at..at + 4].copy_from_slice(&next.to_le_bytes());
            } else if !regular {
                break;
            }
            last = next;
            count += 1;
        }
        body[5] = count as u8;
        let packed = CommandRecord::encode(
            OPCODE,
            record.house_id().into(),
            record.frame_stamp(),
            &body,
        )
        .expect("one fixed-width record");
        result.push(CommandEnvelope::synchronized(packed, first.execute_tick));
        rest.by_ref().take(count - 1).for_each(drop);
    }
    result
}

/// Validate the entire list before applying any order. Longer lists use
/// the stride of the first two ids. An expansion is bounded to 255 actors.
/// Every actor still runs through normal command admission at execution.
pub fn unpack(batch: &CommandRecord) -> Option<impl Iterator<Item = CommandRecord>> {
    let p = batch.payload();
    let count = usize::from(p[5]);
    if batch.opcode() != OPCODE || batch.house_id() < 0 || count == 0 {
        return None;
    }
    let stamp = i32::from_le_bytes(batch.payload_field::<0, 4>());
    let mut order = CommandRecord::encode(p[4], batch.house_id().into(), stamp, &[]).ok()?;
    let payload = order.payload_mut();
    payload[MEGAMISSION_SOURCE_KIND_OFFSET] = ABSTRACT_OBJECT_TARGET_KIND;
    payload[MEGAMISSION_ACTION_OFFSET..MEGAMISSION_OWNED_PAYLOAD_LEN]
        .copy_from_slice(&p[TEMPLATE..ACTORS]);
    if p[4] == MEGAMISSION_OPCODE && payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND
    {
        payload[MEGAMISSION_PLANNING_OFFSET] = 1;
    }
    template(&order)?;
    let mut ids = Vec::with_capacity(count);
    for bytes in p[ACTORS..].chunks_exact(4).take(count) {
        let id = i32::from_le_bytes(bytes.try_into().ok()?);
        if id < 0 {
            return None;
        }
        ids.push(id);
    }
    if count > EXPLICIT {
        let step = ids[1] - ids[0];
        if step == 0 || ids.windows(2).any(|pair| pair[1] - pair[0] != step) {
            return None;
        }
        while ids.len() < count {
            let next = ids.last()?.checked_add(step)?;
            if next < 0 {
                return None;
            }
            ids.push(next);
        }
    }
    Some(ids.into_iter().map(move |id| {
        let mut item = order.clone();
        let payload = item.payload_mut();
        payload[..4].copy_from_slice(&id.to_le_bytes());
        if order.opcode() == MEGAMISSION_OPCODE
            && payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND
        {
            payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
                .copy_from_slice(&id.to_le_bytes());
        }
        item
    }))
}
