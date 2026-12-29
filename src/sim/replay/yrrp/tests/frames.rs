//! The frame stream: records, blocks and orders.

use super::super::frames::read;
use super::*;
use crate::sim::command::MEGAMISSION_OPCODE;

fn varint(mut value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

/// One frame record `distance` frames on, its blocks and its raw events.
fn record(distance: u32, checksum: u16, blocks: &[(u32, &[u8])], events: &[Vec<u8>]) -> Vec<u8> {
    let mut out = varint(distance << 1 | 1);
    out.extend(checksum.to_le_bytes());
    out.extend(varint(events.len() as u32));
    for (tag, bytes) in blocks {
        out.extend(varint(*tag));
        out.extend(varint(bytes.len() as u32));
        out.extend(*bytes);
    }
    out.push(0);
    out.extend(events.concat());
    out
}

fn event(opcode: u8, house: u8, distance: i32, payload: &[u8]) -> Vec<u8> {
    let zigzag = (distance << 1 ^ distance >> 31) as u32;
    [&[opcode, house][..], &varint(zigzag), payload].concat()
}

/// Two records and the end mark.
pub(super) fn sample() -> Vec<u8> {
    let mut order = [0; 23];
    order[..4].copy_from_slice(&1_000_123_u32.to_le_bytes());
    order[4] = 52;
    order[5] = 2;
    [
        record(
            1,
            0xBEEF,
            &[(1, &[2, 4]), (4, &[3]), (77, b"later kind")],
            &[
                event(0x1C, 0, 0, &[1, 0, 9, 1]),
                event(MEGAMISSION_OPCODE, 1, -2, &order),
                event(0x31, 0, 0, &[0x0E; 16]),
                event(0x32, 0, 0, &[9, 0, 0, 0, 1]),
                event(0x2D, 0, 0, &[7, 0, 0, 0]),
            ],
        ),
        record(
            3,
            0x1234,
            &[
                (9, &[2, 1, 3, 0, 0x81, 0x01]),
                (5, &[2, 5, 0xC0, 0x84, 0x3D]),
            ],
            &[],
        ),
        vec![0],
    ]
    .concat()
}

/// A closed recording of these records alone.
fn stream_error(records: &[Vec<u8>]) -> String {
    let sample = Sample {
        stream: [records.concat(), vec![0]].concat(),
        last_frame: 0,
        ..Sample::default()
    };
    sample.error()
}

#[test]
fn frames_read_in_order() {
    let recording = Recording::decode(&Sample::default().build()).unwrap();
    assert!(recording.complete);
    let [opening, last] = &recording.frames[..] else {
        panic!("two frames");
    };
    assert_eq!((opening.frame, opening.checksum), (0, Some(0xBEEF)));
    assert_eq!(opening.speed, Some(3));
    let [
        RecordedEvent::Order(order),
        RecordedEvent::ChatFingerprint { house: 0, draws: 3 },
        RecordedEvent::Order(cheer),
    ] = &opening.events[..]
    else {
        panic!(
            "the timing events alone are passed over: {:?}",
            opening.events
        );
    };
    assert_eq!((order.opcode(), order.house_id()), (MEGAMISSION_OPCODE, 1));
    assert_eq!(order.frame_stamp(), -2);
    assert_eq!(&order.payload()[..6], &[0xBB, 0x42, 0x0F, 0, 52, 2]);
    assert_eq!(cheer.opcode(), 0x2D);
    assert_eq!((last.frame, last.checksum), (3, Some(0x1234)));
    assert_eq!(last.selection_triggers, [5, 1_000_000]);
    let dropped = |house, flagged_frame| DroppedHouse {
        house,
        flagged_frame,
    };
    assert_eq!(last.dropped, [dropped(1, 3), dropped(0, 129)]);
}

#[test]
fn a_damaged_stream_never_panics() {
    let whole = sample();
    for at in 0..whole.len() {
        for value in [0x00, 0x7F, 0x80, 0xFF] {
            let mut stream = whole.clone();
            stream[at] = value;
            let _ = read(&stream);
            let _ = read(&stream[..at]);
        }
    }
}

#[test]
fn a_crashed_recording_keeps_its_whole_frames() {
    let whole = Sample::default();
    let opening = Recording::decode(&whole.build()).unwrap().frames[0].clone();
    // The game died while the second record was being written, before it
    // could finish the stream, close the file or add its statistics.
    let first = record(1, 1, &[], &[]);
    for (kept, stream) in [
        (1, &whole.stream[..whole.stream.len() - 3]),
        (2, &whole.stream[..whole.stream.len() - 1]),
        (0, &first[..first.len() - 1]),
    ] {
        let crashed = Sample {
            settings: format!(
                "{SETTINGS}[ReplayFileHashes]\n0=Ares.dll|00\n1=CnCNet-Spawner.dll|{NEW_SHA1}\n"
            ),
            stream: stream.to_vec(),
            last_frame: 0,
            closed: false,
            statistics: None,
            ..Sample::default()
        };
        let mut unfinished = flate2::Compress::new(flate2::Compression::fast(), false);
        let mut packed = Vec::with_capacity(4096);
        unfinished
            .compress_vec(stream, &mut packed, flate2::FlushCompress::Sync)
            .unwrap();
        let recording = Recording::decode(&crashed.pack(packed)).unwrap();
        assert!(!recording.complete);
        assert_eq!(recording.frames.len(), kept);
        assert_eq!(recording.client, CncnetClient::V9_5_4);
        if kept > 0 {
            assert_eq!(recording.frames[0], opening);
        }
    }
    // Leftover bytes, after the packed stream or after the end mark in it.
    let mut packed = deflate(&whole.stream);
    packed.extend([1, 2, 3]);
    let marked = deflate(&[&whole.stream[..], &[1]].concat());
    for packed in [packed, marked] {
        let crashed = Sample {
            settings: format!("{SETTINGS}[ReplayFileHashes]\n0=CnCNet-Spawner.dll|{NEW_SHA1}\n"),
            last_frame: 0,
            closed: false,
            statistics: None,
            ..Sample::default()
        };
        let recording = Recording::decode(&crashed.pack(packed.clone())).unwrap();
        assert!(!recording.complete);
        assert_eq!(recording.frames.len(), 2);
        // A recording closed normally has none.
        let closed = whole.pack(packed);
        assert_eq!(
            Recording::decode(&closed).unwrap_err().to_string(),
            "the recording's end of frames is damaged"
        );
    }
}

#[test]
fn session_events_are_passed_over_and_not_kept() {
    // Each payload is the address 203.0.113.7 repeated.
    let events: Vec<_> = [
        (0x1A, 0),
        (0x1F, 4),
        (0x22, 0),
        (0x24, 4),
        (0x27, 0),
        (0x28, 4),
        (0x29, 5),
        (0x2D, 4),
    ]
    .into_iter()
    .map(|(opcode, len)| event(opcode, 0, 0, &[203, 0, 113, 7, 203][..len]))
    .collect();
    let (frames, end) = read(&[record(1, 0, &[], &events), vec![0]].concat()).unwrap();
    assert_eq!(end, End::Exact);
    let [RecordedEvent::Order(cheer)] = &frames[0].events[..] else {
        panic!("only the cheer is an order: {:?}", frames[0].events);
    };
    assert_eq!(cheer.opcode(), 0x2D);
}

#[test]
fn a_closed_recording_needs_its_end_and_frame_count() {
    let sample = Sample::default();
    let cut = Sample {
        stream: sample.stream[..sample.stream.len() - 1].to_vec(),
        ..Sample::default()
    };
    assert_eq!(cut.error(), "the recording ends inside its frames");
    let miscounted = Sample {
        last_frame: 4,
        ..Sample::default()
    };
    assert_eq!(miscounted.error(), "the recording's frame count is damaged");
    let trailing = Sample {
        stream: [&sample.stream[..], &[1]].concat(),
        ..Sample::default()
    };
    assert_eq!(trailing.error(), "the recording's end of frames is damaged");
}

#[test]
fn an_unknown_order_names_its_frame() {
    for opcode in [0x2F, 0x33, 0x60, 0xFF] {
        assert_eq!(
            stream_error(&[record(6, 0, &[], &[event(opcode, 0, 0, &[0; 105])])]),
            format!("frame 5 holds an order this version does not know (0x{opcode:02X})")
        );
    }
}

#[test]
fn original_orders_keep_the_original_lengths() {
    let lengths = [
        0, 5, 5, 4, 23, 24, 5, 5, 0, 5, 5, 16, 0, 4, 12, 12, 12, 5, 8, 0, 16, 5, 5, 4, 4, 0, 0, 1,
        7, 0, 10, 4, 5, 2, 0, 4, 4, 104, 64, 0, 4, 5, 10, 0, 5, 4, 12,
    ];
    for (opcode, len) in (0u8..).zip(lengths) {
        // FRAMEINFO is stored in a shorter form.
        let len = if opcode == 0x1C { 4 } else { len };
        let read_with = |len| {
            let first = record(1, 0, &[], &[event(opcode, 0, 0, &vec![1; len])]);
            read(&[first, vec![0]].concat())
        };
        assert!(
            matches!(read_with(len), Ok((_, End::Exact))),
            "0x{opcode:02X}"
        );
        assert!(
            !matches!(read_with(len + 1), Ok((_, End::Exact))),
            "0x{opcode:02X}"
        );
    }
}

#[test]
fn frame_records_are_bounded() {
    let far = record(1 << 22, 0, &[], &[]);
    assert_eq!(
        stream_error(&[far]),
        "the recording's frame number is larger than 2097152"
    );
    let crowded = [varint(2), varint(128 * 128 + 1), vec![0]].concat();
    assert_eq!(
        stream_error(&[crowded]),
        "frame 0 of the recording is damaged: order count"
    );
    let long = [varint(2), varint(0), varint(6), varint((1 << 20) + 1)].concat();
    assert_eq!(
        stream_error(&[long]),
        "frame 0 of the recording is damaged: block length"
    );
    assert_eq!(
        stream_error(&[vec![0xFF; 5]]),
        "frame 0 of the recording is damaged: number"
    );
    assert_eq!(
        stream_error(&[vec![1]]),
        "frame 0 of the recording is damaged: frame number"
    );
}

#[test]
fn a_whole_recording_is_bounded() {
    // Each full frame holds what one frame may, `frames` of them what one
    // recording may, and a last entry is one too many.
    let cheer = event(0x2D, 0, 0, &[0; 4]);
    let list = |entry: &[u8], count: u32| [varint(count), entry.repeat(count as usize)].concat();
    let block = |tag, bytes: Vec<u8>| record(1, 0, &[(tag, &bytes)], &[]);
    for (full, frames, one, error) in [
        (
            record(1, 0, &[], &vec![cheer.clone(); 128 * 128]),
            16,
            record(1, 0, &[], &[cheer]),
            "the recording's order list is larger than 262144",
        ),
        (
            block(5, list(&[7], 4096)),
            16,
            block(5, list(&[7], 1)),
            "the recording's list of selected triggers is larger than 65536",
        ),
        (
            block(9, list(&[1, 3], 32)),
            32,
            block(9, list(&[1, 3], 1)),
            "the recording's list of dropped players is larger than 1024",
        ),
    ] {
        let mut stream = full.repeat(frames);
        assert_eq!(read(&stream).unwrap().0.len(), frames);
        stream.extend(one);
        assert_eq!(read(&stream).unwrap_err().to_string(), error);
    }
}

#[test]
fn malformed_blocks_and_houses_are_refused() {
    let too_many_triggers = [varint(4097), vec![7; 4097]].concat();
    let too_many_dropped = [varint(33), vec![1; 66]].concat();
    for (tag, bytes) in [
        (4, &[7][..]),
        (4, &[]),
        (4, &[1, 1]),
        (5, &[0]),
        (5, &[2, 1]),
        // 4097 whole entries, one more than fits.
        (5, &too_many_triggers),
        (9, &[1, 1]),
        (9, &too_many_dropped),
        (9, &[1, 1, 0, 0]),
    ] {
        assert_eq!(
            stream_error(&[record(1, 0, &[(tag, bytes)], &[])]),
            "frame 0 of the recording is damaged: block",
            "{tag} {bytes:?}"
        );
    }
    assert_eq!(
        stream_error(&[record(1, 0, &[(4, &[1]), (4, &[1])], &[])]),
        "frame 0 of the recording is damaged: block"
    );
    assert_eq!(
        stream_error(&[record(1, 0, &[], &[event(0x2D, 0x80, 0, &[0; 4])])]),
        "frame 0 of the recording is damaged: order"
    );
}
