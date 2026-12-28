//! What the launcher does when its lobby connection misses news, against a lobby on this machine.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use tauri::async_runtime::block_on;
use tauri::test::{mock_app, MockRuntime};
use tauri::{App, Listener};
use tokio_tungstenite::tungstenite::{self, Message};

/// A lobby whose `answer` gets each request's first line. A request without an answer hangs, and
/// while one does, the event stream brings `news`.
fn lobby(answer: impl Fn(&str) -> Option<(u16, Value)> + Send + 'static, news: Value) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, mut hanging) = (None, Vec::new());
        for mut socket in listener.incoming().map(Result::unwrap) {
            let mut start = [0; 21];
            while socket.peek(&mut start).unwrap() < start.len() {}
            if start == *b"GET /v1/events/stream" {
                stream = Some(tungstenite::accept(socket).unwrap());
            } else if let Some((status, body)) = answer(&read_request(&socket)) {
                let body = body.to_string();
                write!(
                    socket,
                    "HTTP/1.1 {status} -\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            } else {
                hanging.push(socket);
            }
            if let (Some(stream), false) = (stream.as_mut(), hanging.is_empty()) {
                stream.send(Message::text(news.to_string())).unwrap();
            }
        }
    });
    url
}

/// Reads a request to its end and gives its first line, in lower case.
fn read_request(socket: &TcpStream) -> String {
    let mut request = BufReader::new(socket);
    let (mut first, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        request.read_line(&mut line).unwrap();
        let line = line.trim_end().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        if first.is_empty() {
            first = line;
        }
    }
    request.take(length).read_to_end(&mut Vec::new()).unwrap();
    first
}

/// A launcher signed in to `lobby_url` that has read its news up to `cursor`.
fn signed_in(lobby_url: String, cursor: u64) -> LobbyManager {
    let manager = LobbyManager::default();
    *block_on(manager.session.lock()) = Some(ActiveSession {
        lobby_url,
        player_id: "p1".to_string(),
        nickname: "Host".to_string(),
        token: "tok".to_string(),
        account: false,
        features: vec![],
        motd: None,
        cursor,
        stream_mode: "ws".to_string(),
        active_match_id: None,
        room_tournament: 0,
        room_quick_coop: false,
        watch_started: HashMap::new(),
    });
    manager
}

/// What the page hears of `event`.
fn heard(app: &App<MockRuntime>, event: &str) -> mpsc::Receiver<Value> {
    let (tx, rx) = mpsc::channel();
    app.listen(event, move |event| {
        let _ = tx.send(serde_json::from_str(event.payload()).unwrap());
    });
    rx
}

fn options(sequence: u64, revision: u64) -> Value {
    json!({
        "events": [{ "sequence": sequence, "kind": "options", "payload": { "revision": revision } }],
        "cursor": sequence,
    })
}

#[test]
fn a_report_the_room_has_moved_past_brings_the_news_the_launcher_missed() {
    let lobby = lobby(
        |request| match request {
            "post /v1/commands http/1.1" => Some((
                409,
                json!({ "error": { "code": "stale_revision", "message": "The room changed." } }),
            )),
            "get /v1/events?after=4 http/1.1" => Some((200, options(5, 8))),
            other => panic!("{other}"),
        },
        Value::Null,
    );
    let app = mock_app();
    let news = heard(&app, "lobby-events");
    let launcher = signed_in(lobby, 4);

    let report = launcher.send_command(app.handle(), "map_status", json!({ "revision": 7 }));
    assert_eq!(
        block_on(report).unwrap_err(),
        "The room changed. (stale_revision)"
    );
    assert_eq!(news.try_recv(), Ok(options(5, 8)));
    assert_eq!(block_on(launcher.session_cursor()), Some(5));
}

#[test]
fn news_does_not_wait_for_a_room_list_that_hangs() {
    let lobby = lobby(|_| None, options(5, 8));
    let app = mock_app();
    let news = heard(&app, "lobby-events");
    let launcher = signed_in(lobby.clone(), 4);

    let _stop = block_on(launcher.spawn_stream_worker(app.handle().clone(), lobby));
    assert_eq!(news.recv_timeout(Duration::from_secs(5)), Ok(options(5, 8)));
}

#[test]
fn a_launcher_whose_missed_news_is_gone_signs_out_and_says_so() {
    let (asked, requests) = mpsc::channel();
    let lobby = lobby(
        move |request| {
            asked.send(request.to_owned()).unwrap();
            let error = json!({ "code": "history_expired", "message": "Sign in again." });
            Some((409, json!({ "error": error })))
        },
        Value::Null,
    );
    let app = mock_app();
    let status = heard(&app, "lobby-status");
    let launcher = signed_in(lobby, 4);

    assert!(block_on(launcher.poll_events_once(app.handle())).is_err());
    let status = status.try_iter().last().unwrap();
    assert_eq!(status["connected"], false);
    assert!(
        status["error"].as_str().unwrap().contains("reconnect"),
        "{status}"
    );
    assert!(block_on(launcher.session.lock()).is_none());
    // The second one is its logout.
    assert_eq!(
        requests.try_iter().collect::<Vec<_>>(),
        [
            "get /v1/events?after=4 http/1.1",
            "post /v1/commands http/1.1"
        ]
    );
}
