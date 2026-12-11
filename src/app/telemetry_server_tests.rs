use super::*;
use crate::map::source::test_support::TestDirectory;

struct Fixture {
    server: TelemetryServer,
    root: TestDirectory,
}

impl Fixture {
    fn new() -> Self {
        let root = TestDirectory::new("telemetry-server");
        root.write("index.html", b"<html>dashboard</html>");
        root.write("dashboard.js", b"export {};\n");
        let server =
            TelemetryServer::start("127.0.0.1:0".parse().unwrap(), root.path().to_path_buf())
                .unwrap();
        Self { server, root }
    }
}

fn request(server: &TelemetryServer) -> String {
    let url = server.bootstrap_url();
    let token = url.split_once("#token=").unwrap().1;
    format!(
        "GET /ws HTTP/1.1\r\nHost: {}\r\nOrigin: http://{}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Protocol: {PROTOCOL}, {AUTH_PREFIX}{token}\r\n\r\n",
        server.addr(),
        server.addr()
    )
}

fn connect(server: &TelemetryServer) -> TcpStream {
    let stream = TcpStream::connect(server.addr()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
}

fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
        assert!(head.len() <= MAX_HTTP_HEAD);
    }
    String::from_utf8(head).unwrap()
}

fn websocket(server: &TelemetryServer) -> TcpStream {
    let mut stream = connect(server);
    stream.write_all(request(server).as_bytes()).unwrap();
    let head = read_head(&mut stream);
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(head.contains("Sec-WebSocket-Protocol: vera-telemetry.v1\r\n"));
    assert!(!head.contains(AUTH_PREFIX));
    stream
}

fn masked(opcode: u8, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= 125);
    let mut bytes = vec![0x80 | opcode, 0x80 | payload.len() as u8, 1, 2, 3, 4];
    bytes.extend(
        payload
            .iter()
            .enumerate()
            .map(|(i, value)| value ^ [1, 2, 3, 4][i % 4]),
    );
    bytes
}

fn frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut head = [0; 2];
    stream.read_exact(&mut head).unwrap();
    assert_eq!(head[0] & 0x80, 0x80);
    assert_eq!(head[1] & 0x80, 0);
    let len = match head[1] {
        126 => {
            let mut len = [0; 2];
            stream.read_exact(&mut len).unwrap();
            u16::from_be_bytes(len) as usize
        }
        127 => {
            let mut len = [0; 8];
            stream.read_exact(&mut len).unwrap();
            usize::try_from(u64::from_be_bytes(len)).unwrap()
        }
        len => usize::from(len),
    };
    assert!(len <= MAX_SNAPSHOT);
    let mut payload = vec![0; len];
    stream.read_exact(&mut payload).unwrap();
    (head[0] & 15, payload)
}

#[test]
fn handshake_requires_exact_host_origin_and_session_credential() {
    let fixture = Fixture::new();
    let original = request(&fixture.server);
    let url = fixture.server.bootstrap_url();
    let token = url.split_once("#token=").unwrap().1;
    let origin_line = format!("Origin: http://{}\r\n", fixture.server.addr());
    let host_line = format!("Host: {}\r\n", fixture.server.addr());
    let wrong_token = if token.starts_with('0') {
        format!("1{}", &token[1..])
    } else {
        format!("0{}", &token[1..])
    };
    let cases = [
        original.replace(&host_line, "Host: attacker.invalid:9741\r\n"),
        original.replace(&host_line, ""),
        original.replace(&host_line, &format!("{host_line}{host_line}")),
        original.replace(&origin_line, "Origin: null\r\n"),
        original.replace(&origin_line, "Origin: https://attacker.invalid\r\n"),
        original.replace(&origin_line, ""),
        original.replace(&origin_line, &format!("{origin_line}{origin_line}")),
        original.replace(token, &wrong_token),
        original.replace(&format!(", {AUTH_PREFIX}{token}"), ""),
        original.replace("Sec-WebSocket-Version: 13", "Sec-WebSocket-Version: 12"),
        original.replace("dGhlIHNhbXBsZSBub25jZQ==", "bm90LXNpeHRlZW4="),
        original.replace("Connection: Upgrade", "Connection: close"),
        original.replace("Upgrade: websocket", "Upgrade: other"),
    ];
    for bad in cases {
        let mut stream = connect(&fixture.server);
        stream.write_all(bad.as_bytes()).unwrap();
        let head = read_head(&mut stream);
        assert!(!head.starts_with("HTTP/1.1 101"), "unauthorized upgrade");
        assert!(!head.contains(token));
    }
    let _accepted = websocket(&fixture.server);
}

#[test]
fn http_parser_rejects_ambiguous_headers_and_bodies() {
    for head in [
        "GET / HTTP/1.1\r\nHost : example",
        "GET / HTTP/1.1\r\nHost: one\r\nhost: two",
        "GET / HTTP/1.1\r\nHost: one\nOrigin: two",
        "GET / HTTP/1.1\r\nHost: one\r\n folded: no",
        "GET / HTTP/1.1\r\nContent-Length: 1",
        "GET / HTTP/1.1\r\nTransfer-Encoding: chunked",
        "GET http://example/ HTTP/1.1\r\nHost: example",
        "GET / HTTP/1.1 extra\r\nHost: example",
        "POST / HTTP/1.1\r\nHost: example",
    ] {
        assert!(Request::parse(head).is_none());
    }
    let oversized = format!(
        "GET /{} HTTP/1.1\r\nHost: example",
        "x".repeat(MAX_HTTP_LINE)
    );
    assert!(Request::parse(&oversized).is_none());
    let too_many = format!(
        "GET / HTTP/1.1\r\n{}",
        (0..=MAX_HEADERS)
            .map(|i| format!("X-{i}: value\r\n"))
            .collect::<String>()
    );
    assert!(Request::parse(&too_many).is_none());
}

#[test]
fn all_data_including_old_commands_is_closed_by_policy() {
    let fixture = Fixture::new();
    for payload in [
        br#"{"cmd":"frame_step"}"#.as_slice(),
        br#"{"cmd":"set_cheats","flags":{}}"#,
        br#"{"cmd":"toggle","switch":"heightmap"}"#,
    ] {
        for opcode in [1, 2] {
            let mut stream = websocket(&fixture.server);
            stream.write_all(&masked(opcode, payload)).unwrap();
            assert_eq!(frame(&mut stream), (8, 1008_u16.to_be_bytes().to_vec()));
        }
    }
    // The rejection does not wait for a giant payload to arrive.
    assert_eq!(parse_client_frame(&[0x81, 0xff]), Err(1008));
}

fn assert_no_frame(stream: &mut TcpStream) {
    stream
        .set_read_timeout(Some(Duration::from_millis(150)))
        .unwrap();
    let mut byte = [0];
    let result = stream.read(&mut byte);
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    assert!(
        matches!(result, Err(ref error) if matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        )),
        "unexpected dashboard frame: {result:?}"
    );
}

fn wait_until(mut predicate: impl FnMut() -> bool) {
    for _ in 0..200 {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("dashboard worker did not apply the subscription in time");
}

#[test]
fn binary_frames_and_screen_subscription_keep_the_read_only_boundary() {
    assert_eq!(encode_binary_frame(b"hi"), [0x82, 2, b'h', b'i']);
    for len in [126, 65535, 65536] {
        let encoded = encode_binary_frame(&vec![0xAB; len]);
        let header = if len > 65535 { 10 } else { 4 };
        assert_eq!(encoded.len(), len + header);
        assert_eq!(encoded[1], if len > 65535 { 127 } else { 126 });
    }
    let on = masked(1, SCREEN_ON);
    assert_eq!(
        parse_client_frame(&on),
        Ok(Some((ControlFrame::Screen(true), on.len())))
    );
    let off = masked(1, SCREEN_OFF);
    assert_eq!(
        parse_client_frame(&off),
        Ok(Some((ControlFrame::Screen(false), off.len())))
    );
    assert_eq!(
        parse_client_frame(&masked(1, b"vera-screen.maybe")),
        Err(1008)
    );
    assert_eq!(parse_client_frame(&masked(2, SCREEN_ON)), Err(1008));
    let start = masked(1, MATCH_START);
    assert_eq!(
        parse_client_frame(&start),
        Ok(Some((ControlFrame::MatchStart, start.len())))
    );
}

#[cfg(feature = "debug-tools")]
#[test]
fn a_debug_build_routes_the_start_button_to_the_start_latch() {
    // A debug build parses every client text frame as a trainer request first.
    // The start latch is transport, not a trainer command: losing it there
    // turned the button into a rejected command and closed the socket.
    let start = masked(1, MATCH_START);
    assert_eq!(
        parse_client_frame_with_debug(&start, true),
        Ok(Some((ControlFrame::MatchStart, start.len())))
    );
}

#[test]
fn the_pause_button_latches_the_latest_request_and_subscribes_to_nothing() {
    let pause = masked(1, MATCH_PAUSE);
    assert_eq!(
        parse_client_frame(&pause),
        Ok(Some((ControlFrame::MatchPause(true), pause.len())))
    );
    let resume = masked(1, MATCH_RESUME);
    assert_eq!(
        parse_client_frame(&resume),
        Ok(Some((ControlFrame::MatchPause(false), resume.len())))
    );
    // A near miss is still refused: the two names are the whole vocabulary.
    assert_eq!(
        parse_client_frame(&masked(1, b"vera-match.paused")),
        Err(1008)
    );
    let fixture = Fixture::new();
    let mut stream = websocket(&fixture.server);
    assert_eq!(fixture.server.take_match_pause(), None);
    stream.write_all(&masked(1, MATCH_PAUSE)).unwrap();
    // The app takes the latch on its next frame, so asking twice before that
    // frame is one pause.
    wait_until(|| fixture.server.take_match_pause() == Some(true));
    assert_eq!(fixture.server.take_match_pause(), None);
    stream.write_all(&masked(1, MATCH_RESUME)).unwrap();
    wait_until(|| fixture.server.take_match_pause() == Some(false));
    // Pausing changes no stream: the picture keeps flowing so the dashboard
    // shows the frozen frame instead of a stalled canvas.
    assert!(!fixture.server.has_screen_clients());
    assert!(!fixture.server.has_audio_clients());
}

#[test]
fn the_end_button_latches_once_and_subscribes_to_nothing() {
    let end = masked(1, MATCH_END);
    assert_eq!(
        parse_client_frame(&end),
        Ok(Some((ControlFrame::MatchEnd, end.len())))
    );
    // Ending is not a trainer command and not a subscription.
    let fixture = Fixture::new();
    let mut stream = websocket(&fixture.server);
    assert!(!fixture.server.take_match_end());
    stream.write_all(&masked(1, MATCH_END)).unwrap();
    wait_until(|| fixture.server.take_match_end());
    assert!(!fixture.server.take_match_end());
    assert!(!fixture.server.has_screen_clients());
    assert!(!fixture.server.has_audio_clients());
}

#[test]
fn the_start_button_latches_once_and_subscribes_to_nothing() {
    let fixture = Fixture::new();
    let mut stream = websocket(&fixture.server);
    assert!(!fixture.server.take_match_start());
    stream.write_all(&masked(1, MATCH_START)).unwrap();
    // The app takes the latch on its next frame; taking it twice yields one
    // start, so two dashboards clicking at once cannot double-start.
    wait_until(|| fixture.server.take_match_start());
    assert!(!fixture.server.take_match_start());
    // Starting a match is not a subscription: it changes no stream.
    assert!(!fixture.server.has_screen_clients());
    assert!(!fixture.server.has_audio_clients());
}

#[test]
fn picture_stream_is_gated_by_subscription_and_never_crowds_out_snapshots() {
    let fixture = Fixture::new();
    let mut stream = websocket(&fixture.server);
    fixture.server.publish_binary(b"unsolicited");
    assert_no_frame(&mut stream);

    stream.write_all(&masked(1, SCREEN_ON)).unwrap();
    wait_until(|| fixture.server.has_screen_clients());
    fixture.server.publish_binary(b"tile-pixels");
    assert_eq!(frame(&mut stream), (2, b"tile-pixels".to_vec()));

    // Snapshots keep their own queue and opcode while pictures are flowing.
    fixture.server.publish("{\"version\":1}".into());
    assert_eq!(frame(&mut stream), (1, b"{\"version\":1}".to_vec()));

    stream.write_all(&masked(1, SCREEN_OFF)).unwrap();
    wait_until(|| !fixture.server.has_screen_clients());
    fixture.server.publish_binary(b"after-unsubscribe");
    assert_no_frame(&mut stream);
}

#[test]
fn controls_validate_mask_bits_lengths_codes_and_utf8() {
    let ping = masked(9, b"hello");
    assert_eq!(
        parse_client_frame(&ping),
        Ok(Some((ControlFrame::Ping(b"hello".to_vec()), ping.len())))
    );
    assert_eq!(parse_client_frame(&ping[..5]), Ok(None));
    for bad in [
        vec![0x89, 0],
        vec![0xc9, 0x80],
        vec![9, 0x80],
        vec![0x80, 0x80],
        vec![0x8b, 0x80],
        vec![0x89, 0xfe],
        masked(8, &[1]),
        masked(8, &1005_u16.to_be_bytes()),
    ] {
        assert_eq!(parse_client_frame(&bad), Err(1002));
    }
    assert_eq!(parse_client_frame(&masked(8, &[3, 232, 0xff])), Err(1007));
}

#[test]
fn control_flood_is_bounded_and_connection_capacity_is_finite() {
    let fixture = Fixture::new();
    let mut stream = websocket(&fixture.server);
    let flood = masked(10, b"pong").repeat(MAX_CONTROLS_PER_SECOND + 1);
    stream.write_all(&flood).unwrap();
    assert_eq!(frame(&mut stream), (8, 1008_u16.to_be_bytes().to_vec()));
    drop(stream);

    // A separate listener avoids racing the just-closed worker's reaping.
    let capped = Fixture::new();
    let clients: Vec<_> = (0..MAX_WORKERS)
        .map(|_| websocket(&capped.server))
        .collect();
    let mut overflow = connect(&capped.server);
    let _ = overflow.write_all(request(&capped.server).as_bytes());
    let mut byte = [0];
    match overflow.read(&mut byte) {
        Ok(0) => (),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
            ) =>
        {
            ()
        }
        other => panic!("excess connection must close promptly: {other:?}"),
    }
    drop(clients);
}

#[test]
fn only_bounded_public_assets_are_served() {
    let fixture = Fixture::new();
    for (path, status) in [
        ("/", 200),
        ("/dashboard.js", 200),
        ("/../Cargo.toml", 404),
        ("/C:/secret", 404),
        ("/\\\\server\\share", 404),
        ("/%2e%2e/Cargo.toml", 404),
        ("/dashboard%2ejs", 404),
        ("//dashboard.js", 404),
        ("/dashboard.js?x=1", 404),
        ("/reports/latest.html", 404),
        ("/types.ts", 404),
        ("/package.json", 404),
    ] {
        let mut stream = connect(&fixture.server);
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
            fixture.server.addr()
        )
        .unwrap();
        let head = read_head(&mut stream);
        assert!(
            head.starts_with(&format!("HTTP/1.1 {status}")),
            "{path}: {head}"
        );
    }
    let file = std::fs::File::create(fixture.root.path().join("types.js")).unwrap();
    file.set_len(MAX_STATIC_FILE as u64 + 1).unwrap();
    assert!(asset_bytes(&fixture.server.shared.web_root, "types.js").is_err());
    std::fs::create_dir(fixture.root.path().join("i18n.js")).unwrap();
    assert!(asset_bytes(&fixture.server.shared.web_root, "i18n.js").is_err());
}

#[cfg(unix)]
#[test]
fn static_symlink_cannot_escape_canonical_root() {
    let fixture = Fixture::new();
    let outside = TestDirectory::new("telemetry-outside");
    outside.write("secret", b"not a dashboard asset");
    std::os::unix::fs::symlink(
        outside.path().join("secret"),
        fixture.root.path().join("types.js"),
    )
    .unwrap();
    assert!(asset_bytes(&fixture.server.shared.web_root, "types.js").is_err());
}

#[test]
fn absolute_deadlines_do_not_restart_after_progress() {
    struct SlowBytes;
    impl Read for SlowBytes {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_millis(5));
            bytes[0] = b'x';
            Ok(1)
        }
    }
    impl Write for SlowBytes {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_millis(5));
            Ok(1)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let stop = AtomicBool::new(false);
    let read = read_request_head(
        &mut SlowBytes,
        &stop,
        Instant::now() + Duration::from_millis(15),
    );
    assert!(matches!(read, Err(error) if error.kind() == io::ErrorKind::TimedOut));
    let write = write_until(
        &mut SlowBytes,
        &[0; 100],
        &stop,
        Instant::now() + Duration::from_millis(15),
    );
    assert!(matches!(write, Err(error) if error.kind() == io::ErrorKind::TimedOut));
    let full_head = vec![b'x'; MAX_HTTP_HEAD];
    assert!(
        read_request_head(
            &mut full_head.as_slice(),
            &stop,
            Instant::now() + IO_DEADLINE
        )
        .is_err()
    );
}

#[cfg(feature = "debug-tools")]
mod debug_command_inbox_tests {
    use super::*;

    const STEP: &[u8] = br#"{"session":7,"command":{"cmd":"frame_step"}}"#;

    #[test]
    fn only_current_enabled_world_can_queue_commands() {
        let mut inbox = CommandInbox::default();
        assert!(inbox.push(STEP).is_err());
        inbox.set_session(Some(7));
        inbox.push(STEP).unwrap();
        inbox.set_session(Some(8));
        assert!(
            inbox.drain(8).is_empty(),
            "old world commands were discarded"
        );
        assert!(inbox.push(STEP).is_err());
        inbox.set_session(Some(7));
        inbox.push(STEP).unwrap();
        inbox.set_session(None);
        assert!(inbox.drain(7).is_empty());
    }

    #[test]
    fn request_schema_and_queue_are_bounded() {
        let mut inbox = CommandInbox::default();
        inbox.set_session(Some(7));
        for bad in [
            br#"{"session":7,"command":{"cmd":"shell","command":"anything"}}"#.as_slice(),
            br#"{"session":7,"command":{"cmd":"frame_step","extra":true}}"#,
            br#"{"session":7,"command":{"cmd":"frame_step"},"extra":true}"#,
            br#"{"session":7,"command":{"cmd":"set_cheats","flags":{"damage_scale":101}}}"#,
            br#"{"session":7,"command":{"cmd":"set_cheats","flags":{"money_target":-1}}}"#,
        ] {
            assert!(
                inbox.push(bad).is_err(),
                "accepted {:?}",
                std::str::from_utf8(bad)
            );
        }
        assert!(inbox.push(&vec![b' '; MAX_REQUEST_BYTES + 1]).is_err());
        for _ in 0..MAX_PENDING_COMMANDS {
            inbox.push(STEP).unwrap();
        }
        assert!(inbox.push(STEP).is_err());
        assert_eq!(inbox.drain(7).len(), MAX_PENDING_COMMANDS);
        inbox.push(STEP).unwrap();
        assert_eq!(inbox.drain(7), vec![DebugCommand::FrameStep {}]);
    }
}
