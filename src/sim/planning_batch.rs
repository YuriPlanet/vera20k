//! Planning Mode clicks share one order across a bounded list of actors.
//! A drawn formation also carries each actor's own destination.
//! A transport may stamp successive packets with different frames.
//! Keep the click's original frame inside the body for waypoint sharing,
//! while only the outer header schedules the command and identifies its sender.

use super::{
    ABSTRACT_OBJECT_TARGET_KIND, COMMAND_RECORD_PAYLOAD_LEN, Command, CommandEnvelope,
    CommandRecord, MEGAMISSION_ACTION_OFFSET, MEGAMISSION_AUXILIARY_KIND_OFFSET,
    MEGAMISSION_AUXILIARY_VALUE_OFFSET, MEGAMISSION_DESTINATION_KIND_OFFSET,
    MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE, MEGAMISSION_OWNED_PAYLOAD_LEN,
    MEGAMISSION_PLANNING_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET, MegaMissionOrder,
    MegaMissionRecord, MegaMissionTarget, NULL_TARGET_KIND,
};

pub const OPCODE: u8 = 0x37;
const CONNECT: u8 = 0x2a;
// Inner batch kind only. The expanded orders are ordinary planning moves.
const FORMATION: u8 = MEGAMISSION_OPCODE | 0x80;
const TEMPLATE: usize = 6;
const ACTORS: usize = TEMPLATE + MEGAMISSION_OWNED_PAYLOAD_LEN - MEGAMISSION_ACTION_OFFSET;
const EXPLICIT: usize = (COMMAND_RECORD_PAYLOAD_LEN - ACTORS) / 4;
const MEMBER_BYTES: usize = 8; // source id and destination cell token
const FORMATION_LIMIT: usize = (COMMAND_RECORD_PAYLOAD_LEN - ACTORS) / MEMBER_BYTES;

pub fn is_formation(batch: &CommandRecord) -> bool {
    batch.opcode() == OPCODE && batch.payload()[4] == FORMATION
}

fn formation_move(record: &CommandRecord) -> bool {
    matches!(
        MegaMissionRecord::decode_planned(record),
        Some((
            MegaMissionRecord {
                order: MegaMissionOrder::Move { .. }
                    | MegaMissionOrder::AttackMove {
                        target: MegaMissionTarget::Null,
                        destination: MegaMissionTarget::Cell { .. },
                    },
                auxiliary: MegaMissionTarget::Cell { .. },
                ..
            },
            1
        ))
    )
}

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
    pack_orders(commands, false)
}

/// Carry a shared waypoint and explicit (actor, cell) pairs, including
/// for a small offline group that must precede a same-frame plan commit.
pub fn pack_formation(commands: Vec<CommandEnvelope>) -> Vec<CommandEnvelope> {
    pack_orders(commands, true)
}

fn write_actor_ids(
    body: &mut [u8],
    first: &CommandEnvelope,
    record: &CommandRecord,
    id: i32,
    rest: &[CommandEnvelope],
) -> usize {
    body[ACTORS..ACTORS + 4].copy_from_slice(&id.to_le_bytes());
    let mut count = 1usize;
    let mut last = id;
    let mut stride = None;
    let mut regular = true;
    for next in rest.iter().take(u8::MAX as usize - 1) {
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
    count
}

/// All fields except the source and the destination value are shared.
/// Keep the pairs in input order so mixed move and attack-move groups
/// split at the same boundaries on every machine.
fn write_formation(
    body: &mut [u8],
    first: &CommandEnvelope,
    record: &CommandRecord,
    rest: &[CommandEnvelope],
) -> usize {
    let mut count = 0;
    let start = MEGAMISSION_DESTINATION_VALUE_OFFSET;
    let end = MEGAMISSION_DESTINATION_KIND_OFFSET;
    let same_order = |other: &CommandRecord| {
        other.opcode() == record.opcode()
            && other.house_id() == record.house_id()
            && other.frame_stamp() == record.frame_stamp()
            && other.payload()[MEGAMISSION_SOURCE_KIND_OFFSET..start]
                == record.payload()[MEGAMISSION_SOURCE_KIND_OFFSET..start]
            && other.payload()[end..MEGAMISSION_OWNED_PAYLOAD_LEN]
                == record.payload()[end..MEGAMISSION_OWNED_PAYLOAD_LEN]
    };
    for next in std::iter::once(first).chain(rest).take(FORMATION_LIMIT) {
        let Command::SynchronizedRecord { record: member } = &next.payload else {
            break;
        };
        if next.execute_tick != first.execute_tick || !same_order(member) {
            break;
        }
        let at = ACTORS + count * MEMBER_BYTES;
        body[at..at + 4].copy_from_slice(&member.payload()[..4]);
        body[at + 4..at + MEMBER_BYTES].copy_from_slice(&member.payload()[start..end]);
        count += 1;
    }
    count
}

fn pack_orders(commands: Vec<CommandEnvelope>, formation: bool) -> Vec<CommandEnvelope> {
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
        let data = template(record).expect("checked planning template");
        body[TEMPLATE..TEMPLATE + data.len()].copy_from_slice(data);
        let count = if formation && formation_move(record) {
            body[4] = FORMATION;
            write_formation(&mut body, &first, record, rest.as_slice())
        } else {
            body[4] = record.opcode();
            write_actor_ids(&mut body, &first, record, id, rest.as_slice())
        };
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
    let formation = is_formation(batch);
    let opcode = if formation { MEGAMISSION_OPCODE } else { p[4] };
    let mut order = CommandRecord::encode(opcode, batch.house_id().into(), stamp, &[]).ok()?;
    let payload = order.payload_mut();
    payload[MEGAMISSION_SOURCE_KIND_OFFSET] = ABSTRACT_OBJECT_TARGET_KIND;
    payload[MEGAMISSION_ACTION_OFFSET..MEGAMISSION_OWNED_PAYLOAD_LEN]
        .copy_from_slice(&p[TEMPLATE..ACTORS]);
    if p[4] == MEGAMISSION_OPCODE && payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND
    {
        payload[MEGAMISSION_PLANNING_OFFSET] = 1;
    }
    template(&order)?;
    if formation && (count > FORMATION_LIMIT || !formation_move(&order)) {
        return None;
    }
    let width = if formation { MEMBER_BYTES } else { 4 };
    let mut ids = Vec::with_capacity(count);
    for bytes in p[ACTORS..].chunks_exact(width).take(count) {
        let id = i32::from_le_bytes(bytes[..4].try_into().ok()?);
        if id < 0 {
            return None;
        }
        if formation {
            // The template only validates the first slot. Check every
            // replacement before dispatching any part of this batch.
            let token = i32::from_le_bytes(bytes[4..].try_into().ok()?);
            MegaMissionTarget::from_order_token(
                token,
                order.payload()[MEGAMISSION_DESTINATION_KIND_OFFSET],
            )?;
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
    Some(ids.into_iter().enumerate().map(move |(index, id)| {
        let mut item = order.clone();
        let payload = item.payload_mut();
        payload[..4].copy_from_slice(&id.to_le_bytes());
        if formation {
            let at = ACTORS + index * MEMBER_BYTES + 4;
            payload[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
                .copy_from_slice(&p[at..at + 4]);
        } else if order.opcode() == MEGAMISSION_OPCODE
            && payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND
        {
            payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
                .copy_from_slice(&id.to_le_bytes());
        }
        item
    }))
}

#[cfg(all(test, tests_sim_command))]
#[test]
fn colossal_formation_validates_each_destination_before_expansion() {
    let orders = [999, 1000, 1001].map(|x| {
        let mut record = CommandRecord::encode(0, 0, 0, &[]).unwrap();
        MegaMissionRecord {
            house_id: 1,
            frame: 13,
            source_id: i32::from(x),
            order: MegaMissionOrder::Move {
                target_x: x,
                target_y: 510,
            },
            auxiliary: MegaMissionTarget::Cell { x: 1000, y: 510 },
        }
        .write_into(&mut record)
        .unwrap();
        record.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 1;
        record
    });
    let batches = pack_formation(
        orders
            .iter()
            .cloned()
            .map(|r| CommandEnvelope::synchronized(r, 13))
            .collect(),
    );
    assert_eq!(batches.len(), 2);
    let mut expanded = Vec::new();
    for (index, cmd) in batches.into_iter().enumerate() {
        let Command::SynchronizedRecord { mut record } = cmd.payload else {
            panic!()
        };
        record.set_frame_stamp(15);
        expanded.extend(unpack(&record).unwrap());
        if index == 1 {
            assert_eq!(record.payload()[5], 2);
            // The template and first destination are still valid.
            let second = ACTORS + MEMBER_BYTES + 4;
            record.payload_mut()[second..second + 4].fill(0);
            assert!(unpack(&record).is_none());
        }
    }
    assert_eq!(expanded, orders);
}
