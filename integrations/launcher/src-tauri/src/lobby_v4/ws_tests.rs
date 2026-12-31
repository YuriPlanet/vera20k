//! What the launcher does when its lobby connection misses news, against a lobby on this machine.
use super::*;
use futures_util::future::{join, join3, join_all};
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
    lobby_reading(move |(request, _)| answer(&request), news)
}

/// As `lobby`, for an `answer` that also reads each request's body.
pub(super) fn lobby_reading(
    mut answer: impl FnMut((String, Value)) -> Option<(u16, Value)> + Send + 'static,
    news: Value,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, mut hanging) = (None, Vec::new());
        for mut socket in listener.incoming().map(Result::unwrap) {
            let mut start = [0; 21];
            while socket.peek(&mut start).unwrap() < start.len() {}
            if start == *b"GET /v1/events/stream" {
                stream = Some(tungstenite::accept(socket).unwrap());
            } else if let Some((status, body)) = answer(read_request(&socket)) {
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
/// any other request's first line, in lower case, and its body.
pub(super) fn read_request(socket: &TcpStream) -> (String, Value) {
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
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    if first.starts_with("post /v1/commands") {
        first = body["operation"].as_str().unwrap().to_owned();
    }
    (first, body)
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
        requests: Default::default(),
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
fn a_player_hears_of_their_new_room_when_the_reply_leaves_it_out() {
    let entered = |sequence, kind: &str, name: &str| {
        let payload = json!({ "channel": { "name": name } });
        json!({ "sequence": sequence, "kind": kind, "payload": payload })
    };
    let chat = [json!({ "sequence": 6, "kind": "chat", "payload": {} })];
    let visits = [(4, "Yuri's_game"), (5, "Boris's_game")];
    let visits = visits.map(|(sequence, name)| entered(sequence, "joined", name));
    for (operation, channel, own, visits) in [
        ("join", json!("Yuri's_game"), "joined", &visits[..]),
        ("join", json!("Yuri's_game"), "joined", &[]),
        (
            "create",
            json!({ "name": "Yuri's_game" }),
            "created",
            &visits[1..],
        ),
    ] {
        let mut expected = [visits, &chat].concat();
        let (first, then) = (expected.clone(), entered(7, own, "Yuri's_game"));
        expected.push(then.clone());
        let lobby = lobby(
            move |request| match request {
                "get /v1/events?after=6 http/1.1" => {
                    Some((200, json!({ "events": [then], "cursor": 7 })))
                }
                command if command == operation => {
                    Some((200, json!({ "events": first, "cursor": 6 })))
                }
                other => panic!("{other}"),
            },
            Value::Null,
        );
        let launcher = signed_in(lobby, 3);

        let payload = json!({ "channel": channel });
        let answer = block_on(launcher.send_command(mock_app().handle(), operation, payload));
        let answer = answer.unwrap();
        assert_eq!(answer.events, expected);
        assert_eq!(answer.cursor, 7);
    }
}

#[test]
fn a_reply_says_nothing_to_a_player_who_has_signed_out_since() {
    let launcher = LobbyManager::default();
    let signs_out = launcher.clone();
    let lobby = lobby(
        move |request| {
            // The launcher asks for the room that the reply has left out.
            if request.starts_with("get") {
                *block_on(signs_out.session.lock()) = None;
            }
            Some((200, options(5, 8)))
        },
        Value::Null,
    );
    *block_on(launcher.session.lock()) = Some(session(lobby, 4));

    let payload = json!({ "channel": "Yuri's_game" });
    let answer = block_on(launcher.send_command(mock_app().handle(), "join", payload));
    assert_eq!(answer.unwrap_err(), "Not signed in to VERA 20000 Online.");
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

#[test]
fn a_request_without_an_answer_goes_out_again_as_the_same_one() {
    let busy = json!({ "error": { "code": "busy", "message": "Later." } });
    let cases = [
        ("options", None),
        ("map_status", Some((503, Value::Null))),
        ("ready", Some((429, busy.clone()))),
        ("start", Some((502, Value::Null))),
        ("join", Some((503, Value::Null))),
        ("create", Some((429, busy))),
    ];
    let app = mock_app();
    block_on(join_all(cases.map(|(operation, failure)| {
        let app = app.handle().clone();
        async move {
            let (asked, requests) = mpsc::channel();
            let launcher = LobbyManager::default();
            let hears_more = launcher.clone();
            let mut failure = Some(failure);
            let lobby = lobby_reading(
                move |(_, body)| {
                    let done = json!({ "kind": "joined", "payload": body["payload"] });
                    asked.send(body).unwrap();
                    // News of the room arrives in between.
                    let mut session = block_on(hears_more.session.lock());
                    session.as_mut().unwrap().cursor = 5;
                    let news = json!({ "events": [done, { "kind": "game_started" }], "cursor": 6 });
                    failure.take().unwrap_or(Some((200, news)))
                },
                Value::Null,
            );
            *launcher.session.lock().await = Some(session(lobby, 4));

            let payload = json!({ "revision": 7, "status": 1, "channel": PUBLIC_CHANNEL_NAME });
            let begun = Instant::now();
            let answer = match operation {
                "create" => {
                    launcher
                        .create_room(&app, "Room", 2, "", true, 1, true)
                        .await
                }
                _ => launcher.send_command(&app, operation, payload).await,
            };
            // A guest who plays from the game looks for the room for three seconds.
            assert!(operation != "create" || begun.elapsed() < Duration::from_secs(3));
            assert_eq!(answer.unwrap().cursor, 6, "{operation}");
            let [mut first, again] = requests.try_iter().collect::<Vec<_>>().try_into().unwrap();
            assert_eq!(first["operation"], operation);
            assert_eq!(first["after"], 4);
            first["after"] = json!(5);
            assert_eq!(first, again);
        }
    })));
}

#[test]
fn a_refused_request_does_not_go_out_again() {
    for (operation, status, error) in [
        ("options", 400, json!({ "code": "invalid_options" })),
        ("start", 503, json!({ "code": "maintenance" })),
        (
            "ready",
            429,
            json!({ "code": "rate_limited", "retry_after": 3 }),
        ),
        // Nobody waits for these, so the player hears of a failure at once.
        ("kick", 503, Value::Null),
        ("join", 503, Value::Null),
        ("create", 503, Value::Null),
        ("map_status", 503, Value::Null),
    ] {
        let (asked, requests) = mpsc::channel();
        let lobby = lobby(
            move |request| {
                asked.send(request.to_owned()).unwrap();
                Some((status, json!({ "error": error })))
            },
            Value::Null,
        );
        let app = mock_app();
        let launcher = signed_in(lobby, 4);
        let downloading = json!({ "status": 2 });
        block_on(launcher.send_command(app.handle(), operation, downloading)).unwrap_err();
        assert_eq!(requests.try_iter().count(), 1, "{operation}");
    }
}

#[test]
fn a_lost_request_gives_way_to_newer_ones() {
    let cases = [
        ("options", "options", 1),
        ("options", "leave", 1),
        ("options", "sign out", 1),
        // The matchbot still has to hear who is searching.
        ("chat", "chat", 2),
    ];
    let app = mock_app();
    block_on(join_all(cases.map(|(lost, newer, tries)| {
        let app = app.handle().clone();
        async move {
            let (asked, requests) = mpsc::channel();
            let mut failure = Some((503, Value::Null));
            let lobby = lobby_reading(
                move |(_, body)| {
                    asked.send(body["payload"].clone()).unwrap();
                    failure.take().or(Some((200, options(5, 8))))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let newer = async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if newer == "sign out" {
                    *launcher.session.lock().await = None;
                } else {
                    launcher.send_command(&app, newer, json!(2)).await.unwrap();
                }
            };
            let (answer, ()) =
                join(launcher.send_until_answered(&app, lost, json!(1)), newer).await;
            assert_eq!(answer.is_ok(), tries == 2);
            let lost = requests.try_iter().filter(|payload| *payload == 1);
            assert_eq!(lost.count(), tries);
        }
    })));
}

#[test]
fn a_slow_answer_still_counts() {
    let mut tries = 0;
    let lobby = lobby_reading(
        move |_| {
            tries += 1;
            (tries == 1).then(|| {
                std::thread::sleep(Duration::from_secs(6));
                (200, options(5, 8))
            })
        },
        Value::Null,
    );
    let app = mock_app();
    let launcher = signed_in(lobby, 4);
    let answer = block_on(launcher.send_command(app.handle(), "ready", json!({})));
    assert_eq!(answer.unwrap().cursor, 5);
}

/// What the lobby was asked to do: the operation, and the channel it named.
fn asked(requests: &mpsc::Receiver<Value>) -> Vec<String> {
    requests
        .try_iter()
        .map(|body| {
            let channel = body["payload"]["channel"].as_str().unwrap_or_default();
            format!("{} {channel}", body["operation"].as_str().unwrap())
        })
        .collect()
}

#[test]
fn a_guest_looks_for_its_room_until_it_opens_or_the_player_leaves() {
    let app = mock_app();
    block_on(join_all([false, true].map(|leaves| {
        let app = app.handle().clone();
        async move {
            let (sent, requests) = mpsc::channel();
            let opens = Instant::now() + Duration::from_secs(5);
            let (mut lists, mut failure) = (0, (!leaves).then_some((503, Value::Null)));
            let lobby = lobby_reading(
                move |(request, body)| {
                    if !request.starts_with("get") {
                        sent.send(body).unwrap();
                        return failure.take().or(Some((200, options(5, 8))));
                    }
                    let mut rooms = vec![
                        json!({ "name": "Host's_game", "game_flags": 0x800, "other_version": true }),
                        // The host's ordinary room.
                        json!({ "name": "Host's_game", "game_flags": 0 }),
                    ];
                    if opens < Instant::now() {
                        rooms.push(json!({ "name": "HOST's_game", "game_flags": 0x801 }));
                    }
                    // The first list never comes.
                    lists += 1;
                    (lists > 1).then(|| (200, json!({ "channels": rooms })))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let search = launcher.join_paired_quick_match(&app, "Host's_game");
            let leave = async {
                if leaves {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    launcher.leave_room(&app).await.unwrap();
                }
            };
            let (search, ()) = join(search, leave).await;
            assert_eq!(search.err(), leaves.then(|| "gave_way".to_string()));
            assert!(opens.elapsed() < Duration::from_secs(9));
            let expected: &[&str] = if leaves {
                &["join Lob_41_2"]
            } else {
                &["join HOST's_game"; 2]
            };
            assert_eq!(asked(&requests), expected);
        }
    })));
}

#[test]
fn leaving_gives_way_to_where_the_player_goes_next() {
    let app = mock_app();
    // A match that is only starting has to be called off first, which takes a second here.
    let cases = [(false, false), (true, false), (false, true), (true, true)];
    block_on(join_all(cases.map(|(starting, searches)| {
        let app = app.handle().clone();
        async move {
            let (sent, requests) = mpsc::channel();
            let active = json!({ "error": { "code": "match_active" } });
            let refused = starting.then_some((409, active));
            let mut failures = refused.into_iter().chain([(503, Value::Null)]);
            let lobby = lobby_reading(
                move |(request, body)| {
                    if request.starts_with("get") {
                        return Some((200, options(5, 8)));
                    }
                    sent.send(body).unwrap();
                    if request == "leave" {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    failures.next().or(Some((200, options(5, 8))))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let search = async {
                if searches {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    launcher.start_quick_match(&app, 0, 0).await.unwrap();
                }
            };
            let (left, ()) = join(launcher.leave_room(&app), search).await;
            assert_eq!(left.is_err(), searches);
            let expected: &[&str] = match (starting, searches) {
                (false, false) => &["join Lob_41_2"; 2],
                (true, false) => &["join Lob_41_2", "leave ", "leave ", "join Lob_41_2"],
                (false, true) => &["join Lob_41_2", "join Lob_40_0", "chat "],
                (true, true) => &["join Lob_41_2", "leave ", "join Lob_40_0", "chat "],
            };
            assert_eq!(asked(&requests), expected);
        }
    })));
}

#[test]
fn only_a_room_that_lets_the_player_in_ends_what_was_under_way() {
    let app = mock_app();
    // How the lobby answers a player who tries another room, what the launcher hears before that,
    // and whether it may go on with what was under way.
    let answers = [
        (200, "", false),
        (403, "", true),
        (503, "a room of the past", true),
        (503, "elsewhere", false),
        (200, "signed out", false),
    ];
    let cases = (0..5).flat_map(|step| answers.map(|answer| (step, answer)));
    block_on(join_all(cases.map(|(step, (status, news, goes_on))| {
        let app = app.handle().clone();
        async move {
            let (sent, requests) = mpsc::channel();
            let mut failure = Some((503, Value::Null));
            let lobby = lobby_reading(
                move |(request, body)| {
                    if request.starts_with("get") {
                        let room = json!({ "name": "Host's_game", "game_flags": 0x800 });
                        return Some((200, json!({ "channels": [room] })));
                    }
                    let elsewhere = body["payload"]["channel"] == "Elsewhere";
                    sent.send(body).unwrap();
                    if !elsewhere {
                        return failure.take().or(Some((200, options(5, 8))));
                    }
                    // Longer than the launcher waits before it asks again.
                    std::thread::sleep(Duration::from_secs(5));
                    let refusal = json!({ "error": { "code": "room_full" } });
                    let refused = (status == 403).then_some(refusal);
                    Some((status, refused.unwrap_or_else(|| options(5, 8))))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let under_way = async {
                let room = "Host's_game";
                match step {
                    0 => launcher.start_quick_match(&app, 0, 0).await,
                    1 => launcher.create_room(&app, room, 2, "", true, 1, true).await,
                    2 => launcher.join_paired_quick_match(&app, room).await,
                    3 => launcher.leave_room(&app).await,
                    _ => launcher.send_command(&app, "ready", json!({})).await,
                }
            };
            let elsewhere = async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let room = json!({ "channel": "Elsewhere", "key": "" });
                launcher.send_command(&app, "join", room).await
            };
            let hears = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let mut session = launcher.session.lock().await;
                if news == "signed out" {
                    *session = None;
                } else if let (Some(session), false) = (session.as_mut(), news.is_empty()) {
                    let joined = json!({ "channel": { "name": news, "kind": 41 }, "members": [] });
                    let joined = json!({ "kind": "joined", "payload": joined });
                    update_session_from_events(session, &[joined]);
                }
            };
            let (outcome, ..) = join3(under_way, elsewhere, hears).await;
            let all = asked(&requests);
            assert_eq!(all[1], "join Elsewhere");
            let went_on = (outcome.is_ok(), all.len() > 2);
            assert_eq!(
                went_on,
                (goes_on, goes_on),
                "{step} {status} {news}: {all:?}"
            );
        }
    })));
}

#[test]
fn a_request_counts_until_a_newer_one_or_another_room_replaces_it() {
    let mut requests = Requests::default();
    let nothing = Value::Null;
    let begun = ["ready", "join", "create"].map(|name| requests.add(name, &nothing));
    let [ready, full, locked] = begun;
    assert_eq!(requests.counts(ready), None);
    requests.remove(full);
    assert_eq!(requests.counts(ready), None);
    requests.remove(locked);
    assert_eq!(requests.counts(ready), Some(true));

    let begun = ["join", "options", "options"].map(|name| requests.add(name, &nothing));
    let [room, old, new] = begun;
    requests.moved(|request| request.id == room);
    let counts = [ready, room, old, new].map(|id| requests.counts(id));
    assert_eq!(counts, [false, true, false, true].map(Some));
    let public = json!({ "channel": PUBLIC_CHANNEL_NAME });
    for (leaving, to) in [("leave", &nothing), ("join", &public)] {
        let ready = requests.add("ready", &nothing);
        assert_eq!(requests.counts(ready), Some(true));
        requests.add(leaving, to);
        assert_eq!(requests.counts(ready), Some(false));
    }
}

#[test]
fn a_search_reaches_the_matchbot_unless_the_player_cancels() {
    let app = mock_app();
    block_on(join_all([false, true].map(|cancels| {
        let app = app.handle().clone();
        async move {
            let (sent, requests) = mpsc::channel();
            let mut last = Value::Null;
            let lobby = lobby_reading(
                move |(request, body)| {
                    if request.starts_with("get") {
                        sent.send(json!({ "operation": "get" })).unwrap();
                        return Some((200, options(5, 8)));
                    }
                    let new = last != body["request_id"];
                    last = body["request_id"].clone();
                    sent.send(body).unwrap();
                    if cancels {
                        std::thread::sleep(Duration::from_secs(1));
                    } else if new {
                        return Some((503, Value::Null));
                    }
                    Some((200, options(5, 8)))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let cancel = async {
                if cancels {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    launcher.cancel_quick_match(&app).await.unwrap();
                }
            };
            let (search, ()) = join(launcher.start_quick_match(&app, 0, 0), cancel).await;
            assert_eq!(search.err(), cancels.then(|| "gave_way".to_string()));
            let expected: &[&str] = if cancels {
                &["join Lob_40_0", "join Lob_41_2", "get "]
            } else {
                &["join Lob_40_0", "join Lob_40_0", "chat ", "chat "]
            };
            assert_eq!(asked(&requests), expected);
        }
    })));
}

#[test]
fn a_step_refused_after_a_cancel_gives_way() {
    let app = mock_app();
    let cases = (0..3).flat_map(|step| [(step, false), (step, true)]);
    block_on(join_all(cases.map(|(step, cancels)| {
        let app = app.handle().clone();
        async move {
            let lobby = lobby_reading(
                |(request, body)| {
                    if request.starts_with("get") {
                        let room = json!({ "name": "Host's_game", "game_flags": 0x800 });
                        return Some((200, json!({ "channels": [room] })));
                    }
                    if body["operation"] == "leave" {
                        return Some((200, options(5, 8)));
                    }
                    std::thread::sleep(Duration::from_secs(1));
                    Some((403, json!({ "error": { "code": "refused" } })))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *launcher.session.lock().await = Some(session(lobby, 4));

            let quick_match = async {
                let room = "Host's_game";
                match step {
                    0 => launcher.start_quick_match(&app, 0, 0).await,
                    1 => launcher.create_room(&app, room, 2, "", true, 1, true).await,
                    _ => launcher.join_paired_quick_match(&app, room).await,
                }
            };
            let cancel = async {
                if cancels {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    launcher.cancel_quick_match(&app).await.unwrap_err();
                }
            };
            let (outcome, ()) = join(quick_match, cancel).await;
            assert_eq!(outcome.unwrap_err() == "gave_way", cancels, "{step}");
        }
    })));
}

#[test]
fn a_launcher_that_hears_nothing_gives_up() {
    // Its clock runs ahead whenever it only waits.
    let ahead = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let app = mock_app();
    for (guest, waits) in [(false, 45..=45), (true, 45..=49)] {
        // It takes every request and never answers.
        let lobby = TcpListener::bind("127.0.0.1:0").unwrap();
        let launcher = signed_in(format!("http://{}", lobby.local_addr().unwrap()), 4);
        let waited = ahead.block_on(async {
            let begun = tokio::time::Instant::now();
            let answer = if guest {
                launcher
                    .join_paired_quick_match(app.handle(), "Host's_game")
                    .await
            } else {
                launcher
                    .send_command(app.handle(), "ready", json!({}))
                    .await
            };
            answer.unwrap_err();
            begun.elapsed().as_secs()
        });
        assert!(waits.contains(&waited), "{waited}");
        lobby.set_nonblocking(true).unwrap();
        let tries = lobby.incoming().take_while(Result::is_ok).count();
        assert!(guest || tries == 5, "{tries}");
    }
}
