use super::*;
use crate::test_fixture::unhex;

fn corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/storage_oracle/lan_ingame_messages.json")
}

#[test]
fn loading_chat_and_taunt_fields_match_original_construction() {
    for case in corpus()["packets"].as_array().unwrap() {
        let original = unhex(case["payload"].as_str().unwrap());
        let name = case["name"].as_str().unwrap();
        let game = case["game"].as_str().unwrap();
        let color = case["color"].as_u64().unwrap() as u32;
        if case["kind"] == "loading" {
            let wire_percent = case["wire_percent"].as_i64().unwrap() as i32;
            let read = LoadingProgressMessage::decode(&original).unwrap();
            assert_eq!(read.name(), name);
            assert_eq!(read.percent(), wire_percent);
            assert_eq!(read.as_bytes(), original);
            let made = LoadingProgressMessage::new(name, wire_percent).unwrap();
            assert_eq!(made.as_bytes(), original);
            continue;
        }
        let read = LanMessage::decode(&original).unwrap();
        assert_eq!(read.name(), name);
        assert_eq!(read.as_bytes().as_slice(), original);
        let made = if case["kind"] == "chat" {
            let text = case["text"].as_str().unwrap();
            let fields = read.in_game_chat_fields().unwrap();
            assert_eq!(fields.text(), text);
            assert_eq!(
                fields.text_units().collect::<Vec<_>>(),
                text.encode_utf16().collect::<Vec<_>>()
            );
            assert_eq!(fields.relay_mask, 0);
            assert_eq!(fields.color, color);
            assert_eq!(fields.game_name_hash, game_name_hash(game));
            assert!(read.in_game_taunt_fields().is_none());
            LanMessage::in_game_chat(name, color, game, text).unwrap()
        } else {
            assert_eq!(case["kind"], "taunt");
            let byte = case["byte"].as_u64().unwrap() as u8;
            let fields = read.in_game_taunt_fields().unwrap();
            assert_eq!(fields.byte, byte);
            assert_eq!(fields.relay_mask, 0);
            assert_eq!(fields.color, color);
            assert_eq!(fields.game_name_hash, game_name_hash(game));
            assert!(read.in_game_chat_fields().is_none());
            LanMessage::in_game_taunt(name, color, game, byte).unwrap()
        };
        // Original chat/taunt leave unrelated buffer bytes untouched. The
        // oracle records executed writes, not a second field-layout model.
        for offset in case["written_offsets"].as_array().unwrap() {
            let offset = offset.as_u64().unwrap() as usize;
            assert_eq!(
                made.as_bytes()[offset],
                original[offset],
                "{} offset{offset:#x}",
                case["kind"]
            );
        }
    }
}

#[test]
fn loading_preserves_signed_percent_and_all_short_record_bytes() {
    for percent in [i32::MIN, -1, 0, 100, i32::MAX] {
        let made = LoadingProgressMessage::new("A\u{100}B", percent).unwrap();
        assert_eq!(made.as_bytes().len(), LOADING_PROGRESS_LEN);
        assert_eq!(made.name_bytes(), b"A");
        let mut bytes = made.as_bytes().to_vec();
        bytes[0x2e] = 0xfe;
        let read = LoadingProgressMessage::decode(&bytes).unwrap();
        assert_eq!(read.percent(), percent);
        assert_eq!(read.as_bytes(), bytes);
    }
    let made = LoadingProgressMessage::new("Host", 25).unwrap();
    assert!(matches!(
        LoadingProgressMessage::decode(&made.as_bytes()[..50]),
        Err(InGameMessageError::WrongLoadingLength { actual: 50 })
    ));
    let mut wrong = made.as_bytes().to_vec();
    wrong[0] = CHAT_KIND as u8;
    assert!(matches!(
        LoadingProgressMessage::decode(&wrong),
        Err(InGameMessageError::WrongLoadingKind { actual: CHAT_KIND })
    ));
}

#[test]
fn chat_preserves_utf16_and_uses_field_capacity_before_color() {
    let text = format!("{}😀", "x".repeat(109));
    let made = LanMessage::in_game_chat("Host", 0xf1234567, "Game", &text).unwrap();
    let fields = made.in_game_chat_fields().unwrap();
    assert_eq!(fields.text(), text);
    assert_eq!(fields.text_units().count(), 111);
    assert_eq!(fields.color, 0xf1234567);
    assert!(matches!(
        LanMessage::in_game_chat("Host", 1, "Game", &"😀".repeat(56)),
        Err(InGameMessageError::ChatTooLong {
            actual: 112,
            maximum: 111
        })
    ));
    let stopped = LanMessage::in_game_chat("Host", 2, "Game", "A\0B").unwrap();
    assert_eq!(stopped.in_game_chat_fields().unwrap().text(), "A");

    let mut raw = made.into_bytes();
    raw[RELAY_OFFSET] = 0xa5;
    raw[CHAT_TEXT_OFFSET..CHAT_TEXT_OFFSET + 4].copy_from_slice(&[0, 0xd8, 0, 0]);
    raw[400] = 0xfe;
    let read = LanMessage::decode(&raw).unwrap();
    let fields = read.in_game_chat_fields().unwrap();
    assert_eq!(fields.relay_mask, 0xa5);
    assert_eq!(fields.text_units().collect::<Vec<_>>(), [0xd800]);
    assert_eq!(fields.text(), "�");
    assert_eq!(read.into_bytes(), raw);
}

#[test]
fn a_scope_tag_rides_behind_the_text_and_native_readers_skip_it() {
    let plain = LanMessage::in_game_chat("Host", 3, "Game", "gg").unwrap();
    assert_eq!(
        plain.in_game_chat_fields().unwrap().scope(),
        ChatScope::Unknown
    );
    for scope in [ChatScope::All, ChatScope::Allied, ChatScope::Private] {
        let mut tagged = plain.clone();
        assert!(tagged.tag_chat_scope(scope));
        let read = LanMessage::decode(tagged.as_bytes()).unwrap();
        let fields = read.in_game_chat_fields().unwrap();
        assert_eq!(fields.scope(), scope);
        assert_eq!(fields.text(), "gg");
        assert_eq!(fields.color, 3);
    }
    // A line that reaches the tag's units keeps its text and carries no tag.
    let long = "x".repeat(CHAT_SCOPE_SLOT);
    let mut full = LanMessage::in_game_chat("Host", 3, "Game", &long).unwrap();
    assert!(!full.tag_chat_scope(ChatScope::Allied));
    let fields = full.in_game_chat_fields().unwrap();
    assert_eq!((fields.text(), fields.scope()), (long, ChatScope::Unknown));
    let short = "x".repeat(CHAT_SCOPE_SLOT - 1);
    let mut fits = LanMessage::in_game_chat("Host", 3, "Game", &short).unwrap();
    assert!(fits.tag_chat_scope(ChatScope::Private));
    assert_eq!(
        fits.in_game_chat_fields().unwrap().scope(),
        ChatScope::Private
    );
    assert_eq!(fits.in_game_chat_fields().unwrap().text(), short);
    // Other records take no tag.
    let mut taunt = LanMessage::in_game_taunt("Host", 1, "Game", 4).unwrap();
    assert!(!taunt.tag_chat_scope(ChatScope::All));
}

#[test]
fn taunt_preserves_raw_byte_and_does_not_repack_it() {
    let made = LanMessage::in_game_taunt("Host", u32::MAX, "Game", 0xff).unwrap();
    let mut raw = made.into_bytes();
    raw[RELAY_OFFSET] = 0x80;
    raw[454] = 0x39;
    let read = LanMessage::decode(&raw).unwrap();
    let fields = read.in_game_taunt_fields().unwrap();
    assert_eq!(fields.byte, 0xff);
    assert_eq!(fields.relay_mask, 0x80);
    assert_eq!(fields.color, u32::MAX);
    assert_eq!(read.into_bytes(), raw);
}

#[test]
fn beacon_records_carry_coord_slot_and_house_at_native_offsets() {
    let placed = BeaconRecord::Placed {
        house: 2,
        slot: 1,
        coord: [0x1a80, -0x80, 0x1a0],
    };
    let made = BeaconMessage::new("Host", placed).unwrap();
    let bytes = made.as_bytes();
    assert_eq!(bytes.len(), BEACON_LEN);
    assert_eq!(&bytes[..4], &0x20u32.to_le_bytes());
    assert_eq!(&bytes[4..9], b"Host\0");
    assert_eq!(&bytes[0x2f..0x33], &0x1a80i32.to_le_bytes());
    assert_eq!(&bytes[0x33..0x37], &(-0x80i32).to_le_bytes());
    assert_eq!(&bytes[0x37..0x3b], &0x1a0i32.to_le_bytes());
    assert_eq!((bytes[0x3b], bytes[0x3c]), (1, 2));
    assert_eq!(BeaconMessage::decode(bytes).unwrap().record(), placed);

    let deleted = BeaconMessage::new("Host", BeaconRecord::Deleted { house: 7, slot: 2 }).unwrap();
    let mut raw = deleted.as_bytes().to_vec();
    assert_eq!(&raw[..4], &0x21u32.to_le_bytes());
    // The receiver sign-extends both bytes.
    raw[0x3c] = 0xff;
    assert_eq!(
        BeaconMessage::decode(&raw).unwrap().record(),
        BeaconRecord::Deleted { house: -1, slot: 2 }
    );
    assert!(matches!(
        BeaconMessage::decode(&raw[..60]),
        Err(InGameMessageError::WrongBeaconLength { actual: 60 })
    ));
    raw[0] = 0x22;
    assert!(matches!(
        BeaconMessage::decode(&raw),
        Err(InGameMessageError::WrongBeaconKind { actual: 0x22 })
    ));
}

#[test]
fn scoped_loading_rejects_a_prior_match_and_prior_final_options() {
    let scope = SessionScope {
        epoch: [7; 16],
        revision: 9,
    };
    let progress = LoadingProgressMessage::new("Host", 100).unwrap();
    let bytes = progress.scoped_bytes(scope);
    let received = LoadingProgressMessage::decode_scoped(&bytes, scope).unwrap();
    assert_eq!(received.name(), "Host");
    assert_eq!(received.percent(), 100);
    assert!(
        LoadingProgressMessage::decode_scoped(
            &bytes,
            SessionScope {
                epoch: [8; 16],
                ..scope
            }
        )
        .is_err()
    );
    assert!(
        LoadingProgressMessage::decode_scoped(
            &bytes,
            SessionScope {
                revision: 10,
                ..scope
            }
        )
        .is_err()
    );
    assert!(LoadingProgressMessage::decode_scoped(progress.as_bytes(), scope).is_err());
}

#[test]
fn beacon_text_carries_slot_house_and_text_at_native_offsets() {
    let text: Vec<u16> = "Go 北".encode_utf16().collect();
    let made = LanMessage::beacon_text("Host", 3, 2, &text).unwrap();
    let bytes = made.as_bytes();
    assert_eq!(bytes.len(), 0x1c7);
    assert_eq!(&bytes[..4], &0x22u32.to_le_bytes());
    assert_eq!(&bytes[4..9], b"Host\0");
    assert_eq!((bytes[0x2f], bytes[0x30]), (2, 3));
    assert_eq!(&bytes[0x31..0x33], &u16::from(b'G').to_le_bytes());
    assert_eq!(&bytes[0x37..0x39], &0x5317u16.to_le_bytes());
    let fields = LanMessage::decode(bytes).unwrap();
    let fields = fields.beacon_text_fields().unwrap();
    assert_eq!((fields.house, fields.slot), (3, 2));
    assert_eq!(fields.text_units(), text);
    // wcsncpy(.., 0x80) copies 128 units at most.
    let long = vec![u16::from(b'a'); 200];
    let made = LanMessage::beacon_text("Host", -1, -1, &long).unwrap();
    let fields = made.beacon_text_fields().unwrap();
    assert_eq!((fields.house, fields.slot), (-1, -1));
    assert_eq!(fields.text_units().len(), 128);
}

#[test]
fn teammate_cursor_round_trips_and_refuses_malformed_bytes() {
    use TeammateCursorMessage as Cursor;
    for point in [None, Some([-120, 4_096]), Some([Cursor::MAX_COORD, 0])] {
        let bytes = Cursor { point }.encode();
        assert_eq!(Cursor::decode(&bytes), Some(Cursor { point }));
        assert_eq!(Cursor::decode(&bytes[..12]), None);
    }
    let far = Cursor {
        point: Some([0, Cursor::MAX_COORD + 1]),
    };
    assert_eq!(Cursor::decode(&far.encode()), None);
    let mut other = Cursor { point: None }.encode();
    other[4] = 2;
    assert_eq!(Cursor::decode(&other), None);
    other[4] = 0;
    other[0] = b'X';
    assert_eq!(Cursor::decode(&other), None);
}

#[test]
fn teammate_selection_splits_round_trips_and_refuses_malformed_bytes() {
    use TeammateSelectionMessage as Selection;
    let ids: Vec<u64> = (0..1_000).map(|id| id << 33).collect();
    for (count, parts) in [(0, 1), (1, 1), (55, 1), (56, 2), (1_000, 8)] {
        let messages = Selection::split(9, &ids[..count]);
        assert_eq!(messages.len(), parts);
        let mut joined = Vec::new();
        for message in messages {
            let bytes = message.encode();
            assert!(bytes.len() <= 455);
            assert_eq!(Selection::decode(&bytes), Some(message.clone()));
            joined.extend(message.ids);
        }
        assert_eq!(joined, ids[..count.min(440)]);
    }
    let good = Selection::split(9, &ids[..2]).remove(0).encode();
    assert_eq!(Selection::decode(&good[..good.len() - 1]), None);
    assert_eq!(Selection::decode(&good[..7]), None);
    for (at, value) in [(0, b'X'), (6, 1), (7, 0), (7, 9)] {
        let mut bad = good.clone();
        bad[at] = value;
        assert_eq!(Selection::decode(&bad), None, "byte {at}");
    }
}
