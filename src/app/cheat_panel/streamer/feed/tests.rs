use super::*;
use std::net::{Ipv4Addr, TcpListener};
use std::time::Duration;
use tungstenite::Message;

#[test]
fn streaks_count_the_final_total_once_and_ignore_chat_and_malformed_gifts() {
    let mut d = Decoder::default();
    for bad in [
        "{",
        r#"{"event":"chat","data":{"giftName":"Rose"}}"#,
        r#"{"event":"gift","data":{"giftName":"Rose","repeatCount":-1}}"#,
        r#"{"event":"gift","data":{"giftName":"Rose","repeatCount":"0"}}"#,
        r##"{"event":"gift","data":{"giftName":"#55"}}"##,
        r#"{"event":"gift","data":{"giftName":"Rose","giftType":1,"repeatCount":3,"repeatEnd":false}}"#,
        r#"{"event":"gift","data":{"gift":{"name":"Rose","type":1},"repeatEnd":0}}"#,
        r#"{"event":"gift","data":{"giftType":1,"giftId":55}}"#,
    ] {
        assert!(d.gift(bad).is_none());
    }
    let final_event = r#"{"event":"gift","data":{"gift":{"name":"Rose","id":55,"type":1},"groupId":"456","repeatEnd":1,"repeatCount":5}}"#;
    let gift = d.gift(final_event).unwrap();
    assert!(gift.matches("rose") && gift.matches("#55"));
    assert_eq!(gift.repeats, 5);
    assert!(d.gift(final_event).is_none());
    let single = r#"{"event":"gift","data":{"giftType":2,"giftId":"56","repeatEnd":false,"msgId":"999876543210"}}"#;
    assert_eq!(d.gift(single).unwrap().label(), "#56");
    assert!(d.gift(single).is_none());
    let separate =
        r#"{"event":"gift","data":{"extendedGiftInfo":{"name":"Lion"},"giftId":56,"msgId":47}}"#;
    assert!(d.gift(separate).unwrap().matches("Lion"));
}

fn wait_for(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < until, "local TikFinity fixture timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn loopback_tikfinity_delivery_handles_pause_bursts_and_disconnect() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let feed = connect_loopback(listener.local_addr().unwrap().port()).unwrap();
    let mut peer = None;
    wait_for(|| {
        peer = listener.accept().ok();
        peer.is_some()
    });
    let (conn, _) = peer.unwrap();
    conn.set_nonblocking(false).unwrap();
    conn.set_nodelay(true).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    conn.set_write_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut ws = tungstenite::accept(conn).unwrap();
    let send = |ws: &mut tungstenite::WebSocket<_>, n| {
        let msg = serde_json::json!({"event":"gift","data":{"giftName":"Rose","msgId":n,"repeatCount":2}});
        ws.send(Message::Text(msg.to_string().into())).unwrap();
    };
    wait_for(|| feed.lock().unwrap().connected);
    send(&mut ws, 99);
    ws.send(Message::Ping(vec![8].into())).unwrap();
    assert!(matches!(ws.read().unwrap(), Message::Pong(_)));
    {
        let mut inbox = feed.lock().unwrap();
        assert!(inbox.paused && inbox.events.is_empty());
        // Simulate a gift buffered during the reader's sleep, immediately
        // before the press. The reader must find the new epoch empty first.
        send(&mut ws, 100);
        inbox.transition(false, false);
    }
    wait_for(|| {
        let inbox = feed.lock().unwrap();
        inbox.accepting()
    });
    assert!(feed.lock().unwrap().events.is_empty());
    send(&mut ws, 1);
    wait_for(|| feed.lock().unwrap().events.len() == 1);
    {
        let mut inbox = feed.lock().unwrap();
        let Event::Gift(received, None) = inbox.events.pop_front().unwrap() else {
            panic!()
        };
        assert!(received.matches("ROSE"));
        assert_eq!(received.repeats, 2);
        inbox.paused = true;
    }
    // Pong orders the preceding messages without relying on OS scheduling.
    send(&mut ws, 2);
    ws.send(Message::Ping(vec![7].into())).unwrap();
    assert!(matches!(ws.read().unwrap(), Message::Pong(_)));
    {
        let mut inbox = feed.lock().unwrap();
        assert!(inbox.events.is_empty());
        send(&mut ws, 101);
        inbox.transition(false, false);
    }
    wait_for(|| {
        let inbox = feed.lock().unwrap();
        inbox.accepting()
    });
    assert!(feed.lock().unwrap().events.is_empty());
    for n in 3..3 + INBOX_LIMIT + 2 {
        send(&mut ws, n);
    }
    wait_for(|| feed.lock().unwrap().dropped == 2);
    assert_eq!(feed.lock().unwrap().events.len(), INBOX_LIMIT);
    ws.close(None).unwrap();
    wait_for(|| feed.lock().unwrap().closed);
}

#[test]
fn viewer_gifts_team_chat_is_opt_in_and_only_matches_the_same_sender() {
    let mut decoder = Decoder::default();
    let join = r#"{"event":"chat","data":{"userId":"9007199254740997","comment":" 2 "}}"#;
    assert!(decoder.event(join, false).is_none());
    let Some(Event::Team {
        viewer, seat: 1, ..
    }) = decoder.event(join, true)
    else {
        panic!()
    };
    let gift = r#"{"event":"gift","data":{"giftName":"Rose","user":{"id":9007199254740997}}}"#;
    assert!(matches!(decoder.event(gift, true), Some(Event::Gift(_, Some(key))) if key == viewer));
    assert!(matches!(
        decoder.event(gift, false),
        Some(Event::Gift(_, None))
    ));
    let other = gift.replace("0997", "0998");
    assert!(
        matches!(decoder.event(&other, true), Some(Event::Gift(_, Some(key))) if key != viewer)
    );
    for text in [
        r#"{"event":"chat","data":{"comment":"2"}}"#,
        r#"{"event":"chat","data":{"userId":0,"comment":"1"}}"#,
        r#"{"event":"chat","data":{"uniqueId":"guest","comment":"1 now"}}"#,
        r#"{"event":"chat","data":{"uniqueId":"guest","comment":"3"}}"#,
    ] {
        assert!(decoder.event(text, true).is_none());
    }
    let join = r#"{"event":"chat","data":{"uniqueId":"Guest","comment":"1"}}"#;
    let Some(Event::Team {
        viewer, seat: 0, ..
    }) = decoder.event(join, true)
    else {
        panic!()
    };
    let gift = r#"{"event":"gift","data":{"giftName":"Rose","user":{"uniqueId":"guest"}}}"#;
    assert!(matches!(decoder.event(gift, true), Some(Event::Gift(_, Some(key))) if key == viewer));
}

#[test]
fn likes_are_positive_deltas_and_do_not_evict_gifts_or_replay_duplicate_messages() {
    let mut decoder = Decoder::default();
    for data in [
        r#"{"totalLikeCount":85000}"#,
        r#"{"likeCount":0}"#,
        r#"{"likeCount":-1}"#,
        r#"{"likeCount":3.5}"#,
        r#"{"likeCount":"4294967296"}"#,
        r#"{"likeCount":null}"#,
    ] {
        let raw = format!(r#"{{"event":"like","data":{data}}}"#);
        assert!(decoder.event(&raw, false).is_none());
    }
    let like = r#"{"event":"like","data":{"likeCount":"15","totalLikeCount":1015,"msgId":"41"}}"#;
    assert!(decoder.event(like, true).is_none());
    let mut inbox = Inbox::default();
    inbox.push(decoder.event(like, false).unwrap());
    assert!(inbox.drain().is_empty(), "no active like rule");
    inbox.track_likes = true;
    let next = like.replace("41", "42");
    inbox.push(decoder.event(&next, false).unwrap());
    assert!(decoder.event(&next, false).is_none());
    let gift = r#"{"event":"gift","data":{"giftId":5655,"msgId":42}}"#;
    inbox.push(decoder.event(gift, false).unwrap());
    for _ in 0..100 {
        let raw = r#"{"event":"like","data":{"likeCount":3}}"#;
        inbox.push(decoder.event(raw, false).unwrap());
    }
    assert_eq!(inbox.dropped, 0);
    let events = inbox.drain();
    assert_eq!(events.len(), 2);
    assert!(matches!(events.front(), Some(Event::Gift(_, None))));
    assert!(matches!(
        events.back(),
        Some(Event::Likes { count: 315, .. })
    ));
    inbox.push(
        decoder
            .event(like.replace("41", "43").as_str(), false)
            .unwrap(),
    );
    inbox.transition(true, false);
    assert!(inbox.drain().is_empty());
}

#[test]
fn recent_gift_metadata_uses_numeric_ids_and_per_gift_prices_without_sender_data() {
    let mut decoder = Decoder::default();
    for raw in [
        r#"{"event":"gift","data":{"giftName":"Doughnut","giftId":"5879","diamondCount":"30","repeatCount":5,"nickname":"private"}}"#,
        r#"{"event":"gift","data":{"gift":{"name":"Doughnut","id":5879,"diamond_count":30}}}"#,
        r#"{"event":"gift","data":{"extendedGiftInfo":{"name":"Doughnut","id":"5879","diamondCount":30}}}"#,
    ] {
        let gift = decoder.gift(raw).unwrap();
        assert_eq!(gift.id, Some(5879));
        assert_eq!(gift.name, "Doughnut");
        assert_eq!(gift.coins, Some(30));
    }
}
