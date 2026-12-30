//! What the launcher does when its lobby connection misses news, against a lobby on this machine.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use tauri::async_runtime::block_on;
use tauri::test::{mock_app, MockRuntime};
use tauri::{App, Listener};
use tokio_tungstenite::tungstenite::{self, Message};

/// A lobby whose `answer` gets each command's operation and the first line of any other request. A
/// request without an answer hangs, and while one does, the event stream brings `news`.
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

/// Reads a request, which has to name the launcher, to its end and gives a command's operation or
/// any other request's first line, in lower case.
fn read_request(socket: &TcpStream) -> String {
    let mut request = BufReader::new(socket);
    let (mut first, mut length, mut named) = (String::new(), 0, false);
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
        named |= line.starts_with("user-agent: vera20k-desktop-launcher/");
        if first.is_empty() {
            first = line;
        }
    }
    assert!(named, "{first}");
    let mut body = Vec::new();
    request.take(length).read_to_end(&mut body).unwrap();
    if first.starts_with("post /v1/commands") {
        let command: Value = serde_json::from_slice(&body).unwrap();
        return command["operation"].as_str().unwrap().to_owned();
    }
    first
}

/// A launcher signed in to `lobby_url` that has read its news up to `cursor`.
fn signed_in(lobby_url: String, cursor: u64) -> LobbyManager {
    let manager = LobbyManager::default();
    *block_on(manager.session.lock()) = Some(session(lobby_url, cursor));
    manager
}

fn session(lobby_url: String, cursor: u64) -> ActiveSession {
    ActiveSession {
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
    }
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
fn a_refusal_for_missed_news_brings_that_news() {
    for (operation, code) in [
        ("map_status", "stale_revision"),
        ("start", "stale_revision"),
        ("start", "not_ready"),
        ("options", "player_not_in_room"),
    ] {
        let lobby = lobby(
            move |request| match request {
                command if command == operation => Some((
                    409,
                    json!({ "error": { "code": code, "message": "Refused." } }),
                )),
                "get /v1/events?after=4 http/1.1" => Some((200, options(5, 8))),
                other => panic!("{other}"),
            },
            Value::Null,
        );
        let app = mock_app();
        let news = heard(&app, "lobby-events");
        let launcher = signed_in(lobby, 4);

        let command = launcher.send_command(app.handle(), operation, json!({ "revision": 7 }));
        assert_eq!(block_on(command).unwrap_err(), format!("Refused. ({code})"));
        assert_eq!(news.try_recv(), Ok(options(5, 8)), "{operation}");
        assert_eq!(block_on(launcher.session_cursor()), Some(5));
    }
}

#[test]
fn a_host_hears_of_its_own_start_when_the_reply_leaves_it_out() {
    let news = |sequence, kind| json!({ "events": [{ "sequence": sequence, "kind": kind }], "cursor": sequence });
    let lobby = lobby(
        move |request| match request {
            "start" => Some((200, news(5, "chat"))),
            "get /v1/events?after=5 http/1.1" => Some((200, news(6, "game_started"))),
            other => panic!("{other}"),
        },
        Value::Null,
    );
    let app = mock_app();
    let page = heard(&app, "lobby-events");
    let launcher = signed_in(lobby, 4);

    block_on(launcher.send_command(app.handle(), "start", json!({}))).unwrap();
    assert_eq!(
        page.try_iter().collect::<Vec<_>>(),
        [news(5, "chat"), news(6, "game_started")]
    );
}

#[test]
fn nothing_follows_a_leave_that_could_undo_the_next_join() {
    for (starting, expected) in [
        (false, vec!["join"]),
        (
            true,
            vec!["join", "get /v1/events?after=4 http/1.1", "leave", "join"],
        ),
    ] {
        let (asked, requests) = mpsc::channel();
        let starting = std::cell::Cell::new(starting);
        let lobby = lobby(
            move |request| {
                asked.send(request.to_owned()).unwrap();
                if request == "leave" {
                    starting.set(false);
                }
                Some(if request == "join" && starting.get() {
                    let error = json!({ "code": "match_active", "message": "Refused." });
                    (409, json!({ "error": error }))
                } else {
                    (200, json!({ "events": [], "cursor": 4 }))
                })
            },
            Value::Null,
        );
        let launcher = signed_in(lobby, 4);

        block_on(launcher.leave_room(mock_app().handle())).unwrap();
        assert_eq!(requests.try_iter().collect::<Vec<_>>(), expected);
    }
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
    assert_eq!(
        requests.try_iter().collect::<Vec<_>>(),
        ["get /v1/events?after=4 http/1.1", "logout"]
    );
}

#[test]
fn a_match_outlasts_missed_news_while_the_lobby_is_busy() {
    for (resume, signed_in) in [(503, true), (404, false)] {
        let lobby = lobby(
            move |request| {
                let resumes = request.starts_with("get /v1/match/resume");
                let error = json!({ "code": "refused", "message": "Refused." });
                Some((
                    if resumes { resume } else { 409 },
                    json!({ "error": error }),
                ))
            },
            Value::Null,
        );
        let launcher = LobbyManager::default();
        *block_on(launcher.session.lock()) = Some(ActiveSession {
            active_match_id: Some("m1".to_string()),
            ..session(lobby, 4)
        });

        let poll = block_on(launcher.poll_events_once(mock_app().handle()));
        assert_eq!(poll.is_ok(), signed_in, "{resume}");
        assert_eq!(block_on(launcher.session.lock()).is_some(), signed_in);
    }
}

#[test]
fn an_answer_that_outlasts_its_sign_in_leaves_the_next_one_alone() {
    for status in [200, 401, 409] {
        let launcher = LobbyManager::default();
        let signs_in_again = launcher.clone();
        let mut answer = options(9, 8);
        (answer["match_id"], answer["relay"]) = (json!("m1"), json!({}));
        let lobby = lobby(
            move |_| {
                let mut session = block_on(signs_in_again.session.lock());
                session.as_mut().unwrap().token = "next".to_string();
                Some((status, answer.clone()))
            },
            Value::Null,
        );
        let app = mock_app();
        let news = heard(&app, "lobby-events");
        *block_on(launcher.session.lock()) = Some(session(lobby.clone(), 4));
        assert!(block_on(launcher.poll_events_once(app.handle())).is_err());
        assert!(news.try_recv().is_err(), "{status}");
        assert_eq!(block_on(launcher.session_cursor()), Some(4), "{status}");

        *block_on(launcher.session.lock()) = Some(session(lobby.clone(), 4));
        assert!(block_on(launcher.send_command(app.handle(), "chat", json!({}))).is_err());
        assert!(news.try_recv().is_err(), "{status}");
        assert_eq!(block_on(launcher.session_cursor()), Some(4), "{status}");

        *block_on(launcher.session.lock()) = Some(session(lobby, 4));
        assert!(block_on(launcher.resume_match(app.handle(), "m1")).is_err());
        assert!(news.try_recv().is_err(), "{status}");
        assert_eq!(block_on(launcher.session_cursor()), Some(4), "{status}");
    }
}
