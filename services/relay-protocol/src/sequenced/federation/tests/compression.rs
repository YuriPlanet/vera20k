//! Byte fixtures from the EventPacketCodec run layout, without a relay -> game dependency.
use super::*;

pub(super) fn mission(ids: &[u32], attack: bool, target: u32) -> Vec<u8> {
    let mut raw = vec![0x04, ids.len() as u8];
    raw.extend(ids[0].to_le_bytes());
    raw.push(0x34);
    if attack {
        raw.extend([1, 0]);
        raw.extend(target.to_le_bytes());
        raw.extend([0x34, 0, 0, 0, 0, 0]);
    } else {
        raw.extend([2, 0, 0, 0, 0, 0, 0]);
        raw.extend(target.to_le_bytes());
        raw.push(0x0b);
    }
    raw.extend(ids[0].to_le_bytes());
    raw.extend([0, 0]);
    for id in &ids[1..] {
        raw.extend(id.to_le_bytes());
        raw.push(0x34);
    }
    raw
}

fn round_trip(raw: &[u8]) -> Vec<u8> {
    let packed = commands::encode(raw).unwrap();
    assert!(packed.len() < raw.len());
    assert_eq!(commands::original_len(&packed).unwrap(), raw.len());
    assert_eq!(commands::decode(&packed).unwrap(), raw);
    for end in 0..packed.len() {
        assert_eq!(commands::decode(&packed[..end]), Err(RelayError::Malformed));
    }
    let mut trailing = packed.clone();
    trailing.push(0);
    assert_eq!(commands::decode(&trailing), Err(RelayError::Malformed));
    packed
}

#[test]
fn command_vectors_keep_order_and_exact_nonstandard_fields() {
    // Absolute, ZigZag differences and negative stride, respectively.
    assert_eq!(
        round_trip(&mission(&[2, 4], false, 1000)),
        [4, 2, 232, 7, 2, 4]
    );
    assert_eq!(
        round_trip(&mission(&[300, 299, 301], true, 12)),
        [9, 3, 12, 172, 2, 1, 4]
    );
    assert_eq!(
        round_trip(&mission(&[300, 299, 298], false, 1)),
        [6, 3, 1, 172, 2, 1]
    );
    let raw = mission(&[301, 1, 90, 90, 300, u32::MAX], false, 72064);
    for offset in 7..25 {
        let mut changed = raw.clone();
        changed[offset] ^= 0x80;
        round_trip(&changed);
    }
    for n in 1..=98 {
        let ids = (0..n)
            .map(|i| (i as u32).wrapping_mul(0x91ce_739b))
            .collect::<Vec<_>>();
        round_trip(&mission(&ids, n % 2 == 0, u32::MAX));
    }
    round_trip(&mission(&[u32::MAX; 98], true, 0));
    // Extreme steps cover the entire unsigned ID range.
    for (first, last) in [(0, u32::MAX), (u32::MAX, 0)] {
        let mut bytes = vec![5, 2, 1];
        crate::varint::write(u64::from(first), &mut bytes);
        crate::varint::write(2 * u64::from(u32::MAX) - u64::from(last == 0), &mut bytes);
        assert_eq!(
            commands::decode(&bytes).unwrap(),
            mission(&[first, last], false, 1)
        );
    }
}

#[test]
fn move_together_preserves_each_destination_and_requires_one_group() {
    let mut raw = vec![];
    for id in 1u32..=39 {
        raw.push(0x36);
        raw.extend(id.to_le_bytes());
        raw.extend(u32::MAX.to_le_bytes());
        raw.extend([12, 0, 9, 0]);
    }
    assert_eq!(round_trip(&raw)[0], 14);
    raw[22] = 100;
    assert_eq!(round_trip(&raw)[0], 18);
    raw[18] ^= 1;
    assert!(commands::encode(&raw).is_none());
    assert!(commands::encode(&raw[..raw.len() - 1]).is_none());
}

#[test]
fn ineligible_or_unprofitable_batches_stay_raw() {
    let mut cache = mission(&[7], true, 1);
    cache[1] = 0;
    let mut mixed = mission(&[4, 5], false, 0);
    mixed.push(0x36);
    let mut other_kind = mission(&[1, 2], true, 4);
    other_kind[29] = 0;
    let mut literal = mission(&[u32::MAX], false, 0);
    literal[8] = 7; // Literal + five-byte id costs exactly 25 bytes.
    for raw in [
        cache,
        mixed,
        other_kind,
        literal,
        vec![4],
        vec![0x36],
        vec![5; 512],
    ] {
        assert!(commands::encode(&raw).is_none());
        let entry = Contribution::new(1, 0, 1, &raw);
        assert_eq!(&entry.wire[ENTRY_HEADER..], raw);
        assert_eq!(entry.original_len, entry.wire.len());
    }
    let raw = mission(&[1, 2, 3], false, 0);
    for (source, batch) in [(CONTROL_SOURCE, RATE_BATCH), (0, 0)] {
        assert_eq!(
            &Contribution::new(1, source, batch, &raw).wire[ENTRY_HEADER..],
            raw
        );
    }
}

#[test]
fn rejects_bad_modes_lengths_noncanonical_integers_and_overflow() {
    for bytes in [
        &[4, 0, 1, 1][..],
        &[4, 99, 1, 1],
        &[12, 40, 1, 1],
        &[7, 1, 1, 1],
        &[20, 1, 1, 1],
        &[6, 1, 1, 1],
        &[4, 1, 128, 0, 1],
        &[4, 1, 1, 128, 0],
        &[5, 2, 1, 0, 1],
        &[5, 2, 1, 255, 255, 255, 255, 15, 2],
        &[5, 2, 1, 1, 255, 255, 255, 255, 31],
        &[4, 1, 1, 128, 128, 128, 128, 16],
        &[6, 3, 1, 1, 1],
    ] {
        assert_eq!(
            commands::decode(bytes),
            Err(RelayError::Malformed),
            "{bytes:?}"
        );
    }
}

#[test]
fn only_validated_wire_bytes_enter_the_reorder_cache() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let raw = mission(&(1..=98).collect::<Vec<_>>(), false, 72064);
    let mut entries = vec![];
    for id in 2..=4 {
        entries.extend(Contribution::new(2, 0, id, &raw).wire);
    }
    let body = Header {
        first: 1,
        count: 3,
        sealed: 2,
        ..Header::default()
    }
    .encode(&entries);
    assert!(raw.len() * 3 > MAX_DATAGRAM);
    let mut bad = body.clone();
    *bad.last_mut().unwrap() = 128;
    assert!(
        fed.receive_frame(0, &bad, room.ordering.as_mut(), Some(25))
            .is_err()
    );
    assert!(fed.links[0].pending_frames.is_empty() && fed.links[0].echo.is_none());
    fed.receive_frame(0, &body, room.ordering.as_mut(), Some(30))
        .unwrap();
    assert_eq!(&*fed.links[0].pending_frames[&1].body, body.as_slice());
    fed.receive_frame(
        0,
        &super::long_haul::test_body(0, 1, 1),
        room.ordering.as_mut(),
        Some(45),
    )
    .unwrap();
    assert_eq!(fed.links[0].inbox_next, 4);
    assert!(fed.links[0].pending_frames.is_empty());
    let pending = &room.ordering.as_ref().unwrap().pending[&2];
    assert_eq!(pending.len(), 3);
    assert!(pending.iter().all(|p| p.opaque == raw));
}

#[test]
fn compressed_control_departure_and_excess_expansion_are_invalid() {
    let raw = mission(&[0; 98], false, 0);
    let entry = Contribution::new(1, 0, 1, &raw);
    assert!(entry.wire[14] & 128 != 0);
    for (source, id) in [(CONTROL_SOURCE, RATE_BATCH), (0, 0), (1, 1)] {
        let mut b = entry.wire.clone();
        b[4] = source;
        b[5..13].copy_from_slice(&id.to_le_bytes());
        assert!(frame::read_entries(Reader(&b), 1, 1, true).is_err());
    }
    let many = entry.wire.repeat(33);
    assert!(many.len() + frame::MIN_HEADER + LINK_HEADER + MAC_LEN <= MAX_DATAGRAM);
    assert!(frame::read_entries(Reader(&many), 33, 1, true).is_err());
}

#[cfg(feature = "federation-fec")]
#[test]
fn large_fec_still_protects_small_encodings_of_large_commands() {
    for (n, large) in [(23, false), (24, true), (98, true)] {
        let raw = mission(&vec![500; n], false, 1000);
        let wire = Contribution::new(1, 0, 1, &raw).wire;
        assert!(wire.len() < PIGGYBACK_BYTES);
        let body = Header {
            count: 1,
            ..Header::default()
        }
        .encode(&wire);
        assert_eq!(frame::over_repeat_budget(&body), large);
    }
}
