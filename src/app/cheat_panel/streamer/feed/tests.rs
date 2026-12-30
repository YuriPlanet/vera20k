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
    conn.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    conn.set_write_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut ws = tungstenite::accept(conn).unwrap();
    let send = |ws: &mut tungstenite::WebSocket<_>, n| {
        let msg = serde_json::json!({"event":"gift","data":{"giftName":"Rose","msgId":n,"repeatCount":2}});
        ws.send(Message::Text(msg.to_string().into())).unwrap();
    };
    wait_for(|| feed.lock().unwrap().connected);
    send(&mut ws, 1);
    wait_for(|| feed.lock().unwrap().gifts.len() == 1);
    {
        let mut inbox = feed.lock().unwrap();
        let received = inbox.gifts.pop_front().unwrap();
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
        assert!(inbox.gifts.is_empty());
        inbox.paused = false;
    }
    for n in 3..3 + INBOX_LIMIT + 2 {
        send(&mut ws, n);
    }
    wait_for(|| feed.lock().unwrap().dropped == 2);
    assert_eq!(feed.lock().unwrap().gifts.len(), INBOX_LIMIT);
    ws.close(None).unwrap();
    wait_for(|| feed.lock().unwrap().closed);
}
