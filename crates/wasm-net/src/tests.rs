use super::*;
use std::time::Duration;

#[test]
fn rejects_disallowed_wasi_filesystem_import() {
    let wasm = wat::parse_str(
        r#"(module
            (import "wasi_snapshot_preview1" "sock_accept" (func (param i32)))
            (memory (export "memory") 1)
        )"#,
    )
    .unwrap();
    let err = abi::validate_module_imports(&wasm).unwrap_err();
    assert!(err.contains("sock_accept"), "unexpected error: {err}");
}

#[test]
fn policy_blocks_loopback_by_default() {
    let policy = NetPolicy::default();
    assert!(!policy.check_host("localhost"));
    assert!(!policy.check_host("sub.localhost"));
    assert!(!policy.check_host("127.0.0.1"));
    assert!(!policy.check_host("[::1]"));
    assert!(!policy.check_host("[::ffff:127.0.0.1]"));
    assert!(!policy.check_host("0.0.0.0"));
    assert!(!policy.check_host("[::]"));
    assert!(!policy.check_addr("[::ffff:127.0.0.1]:443".parse().unwrap()));
    assert!(!policy.check_addr("0.0.0.0:443".parse().unwrap()));
    assert!(!policy.check_addr("[::]:443".parse().unwrap()));
    assert!(policy.check_host("derp.example.com"));
    assert!(policy.check_host("203.0.113.10"));
    assert!(policy.check_addr("203.0.113.10:443".parse().unwrap()));
}

#[test]
fn enforces_max_linear_memory_bytes_limit() {
    let wasm = wat::parse_str(
        r#"(module
            (import "vera:net@1.0" "net_report_status" (func $report (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "grow_denied")
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                ;; Attempt to grow by 16 pages (1 MiB) under a 256 KiB cap -> must return -1.
                (if (i32.eq (memory.grow (i32.const 16)) (i32.const -1))
                    (then (drop (call $report (i32.const -12) (i32.const 0) (i32.const 11))))
                )
                (i32.const 0)
            )
            (func (export "vera_net_poll") (param i64) (result i32) (i32.const 0))
        )"#,
    )
    .unwrap();

    let policy = NetPolicy {
        max_linear_memory_bytes: 256 * 1024,
        ..NetPolicy::default()
    };
    let mut handle = NetTransportHandle::spawn(wasm, policy).unwrap();
    handle.start_host(1234, 1236).unwrap();

    let mut saw_denied = false;
    for _ in 0..200 {
        if matches!(handle.status(), NetTransportStatus::Error(ref m) if m == "grow_denied") {
            saw_denied = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_denied, "expected memory.grow denial, got {:?}", handle.status());
    handle.stop();
}

#[test]
fn stop_interrupts_infinite_wasm_loop_promptly() {
    let wasm = wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (func (export "vera_net_poll") (param i64) (result i32)
                (loop $spin (br $spin))
                (i32.const 0)
            )
        )"#,
    )
    .unwrap();

    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    thread::sleep(Duration::from_millis(25));
    let started = Instant::now();
    handle.stop();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "epoch interruption should terminate infinite Wasm loop promptly (took {:?})",
        started.elapsed()
    );
}

#[test]
fn rehosting_resets_stale_share_address_to_bootstrapping() {
    let wasm = wat::parse_str(
        r#"(module
            (import "vera:net@1.0" "net_set_share_address" (func $set_addr (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (global $calls (mut i32) (i32.const 0))
            (data (i32.const 0) "ovTESTADDR1")
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                (global.set $calls (i32.add (global.get $calls) (i32.const 1)))
                (if (i32.eq (global.get $calls) (i32.const 1))
                    (then (drop (call $set_addr (i32.const 0) (i32.const 11))))
                )
                (i32.const 0)
            )
            (func (export "vera_net_poll") (param i64) (result i32) (i32.const 0))
        )"#,
    )
    .unwrap();

    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    handle.start_host(1234, 1236).unwrap();
    for _ in 0..200 {
        if handle.share_address().as_deref() == Some("ovTESTADDR1") {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(handle.share_address().as_deref(), Some("ovTESTADDR1"));

    // Second start_host must clear the stale Ready address back to Bootstrapping.
    handle.start_host(1234, 1236).unwrap();
    let mut reset = false;
    for _ in 0..200 {
        if matches!(handle.status(), NetTransportStatus::Bootstrapping) {
            reset = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(reset, "expected Bootstrapping on re-host, got {:?}", handle.status());
    handle.stop();
}

#[test]
fn synthetic_transport_publishes_share_address_and_echoes_datagrams() {
    let wasm = wat::parse_str(
        r#"(module
            (import "vera:net@1.0" "net_set_share_address" (func $set_addr (param i32 i32) (result i32)))
            (import "vera:net@1.0" "game_poll_outbound" (func $poll_out (param i32 i32 i32) (result i32)))
            (import "vera:net@1.0" "game_deliver_datagram" (func $deliver (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "ovTESTADDR0001")
            (func (export "vera_net_init") (result i32) (i32.const 0))
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                (call $set_addr (i32.const 0) (i32.const 14))
            )
            (func (export "vera_net_poll") (param i64) (result i32)
                (local $len i32)
                (local.set $len (call $poll_out (i32.const 64) (i32.const 128) (i32.const 512)))
                (if (i32.gt_s (local.get $len) (i32.const 0))
                    (then
                        (drop (call $deliver
                            (i32.const 0x0ac80001) ;; 10.200.0.1
                            (i32.const 1234)
                            (i32.const 1234)
                            (i32.const 128)
                            (local.get $len)))
                    )
                )
                (i32.const 0)
            )
            (func (export "vera_net_stop") (result i32) (i32.const 0))
        )"#,
    )
    .unwrap();

    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    handle.start_host(1234, 1236).unwrap();

    let mut ready = false;
    for _ in 0..100 {
        if handle.share_address().as_deref() == Some("ovTESTADDR0001") {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(ready, "expected share address, got {:?}", handle.status());

    let peer = Ipv4Addr::new(10, 200, 0, 1);
    assert!(handle.send_datagram(NetDatagram {
        peer,
        src_port: 1234,
        dst_port: 1234,
        payload: b"hello-overlay".to_vec(),
    }));

    let mut echoed = None;
    for _ in 0..100 {
        if let Some(pkt) = handle.recv_datagram() {
            echoed = Some(pkt);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let echoed = echoed.expect("expected echoed virtual datagram");
    assert_eq!(echoed.peer, peer);
    assert_eq!(echoed.payload, b"hello-overlay");

    handle.stop();
    assert_eq!(handle.share_address(), None);
    assert_eq!(handle.status(), NetTransportStatus::Idle);
}

#[test]
fn loopback_tcp_connect_is_denied_with_eacces() {
    let wasm = wat::parse_str(
        r#"(module
            (import "vera:net@1.0" "tcp_connect" (func $tcp_connect (param i32 i32 i32 i32) (result i32)))
            (import "vera:net@1.0" "net_report_status" (func $report (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "127.0.0.1")
            (data (i32.const 16) "denied")
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                (local $rc i32)
                (local.set $rc (call $tcp_connect (i32.const 0) (i32.const 9) (i32.const 80) (i32.const 0)))
                (if (i32.eq (local.get $rc) (i32.const -13))
                    (then (drop (call $report (i32.const -13) (i32.const 16) (i32.const 6))))
                )
                (i32.const 0)
            )
            (func (export "vera_net_poll") (param i64) (result i32) (i32.const 0))
        )"#,
    )
    .unwrap();

    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    handle.start_host(1234, 1236).unwrap();

    let mut got_denied = false;
    for _ in 0..100 {
        if matches!(handle.status(), NetTransportStatus::Error(ref s) if s == "denied") {
            got_denied = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(got_denied, "expected EACCES status, got {:?}", handle.status());
    handle.stop();
}

#[test]
fn leaving_the_lobby_does_not_wait_for_a_blocked_worker() {
    // Model a worker still inside a system call. Release it only after
    // the game thread has been free to move on from the lobby.
    let (released, wait) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let (control_tx, controls) = mpsc::sync_channel(1);
    let (outbound_tx, _outbound) = mpsc::sync_channel(1);
    let (_inbound, inbound_rx) = mpsc::sync_channel(1);
    let stopped = Arc::new(AtomicBool::new(false));
    let interrupted = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&interrupted);
    let worker = thread::spawn(move || {
        let released_by_caller = wait.recv_timeout(Duration::from_secs(2)).is_ok();
        let _ = finished.send(released_by_caller);
    });
    let handle = NetTransportHandle {
        control_tx,
        io: Arc::new(NetTransportIo {
            outbound_tx: Mutex::new(outbound_tx),
            inbound_rx: Mutex::new(inbound_rx),
        }),
        status: Arc::new(Mutex::new(NetTransportStatus::Bootstrapping)),
        stop_flag: Arc::clone(&stopped),
        interrupt: Arc::new(move || signal.store(true, Ordering::Release)),
        worker: Some(worker),
    };
    drop(handle);
    let _ = released.send(());
    assert!(stopped.load(Ordering::Acquire));
    assert!(interrupted.load(Ordering::Acquire));
    assert!(matches!(controls.try_recv(), Ok(ControlCmd::Stop)));
    assert!(
        done.recv_timeout(Duration::from_secs(2)).unwrap(),
        "the lobby waited for the worker"
    );
}

#[test]
fn a_transport_exit_retires_the_invitation() {
    let wasm = wat::parse_str(
        r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (import "vera:net@1.0" "net_set_share_address" (func $publish (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "invite")
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                (drop (call $publish (i32.const 0) (i32.const 6)))
                (call $exit (i32.const 0))
                (i32.const 0))
        )"#,
    )
    .unwrap();
    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    handle.start_host(1234, 1236).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !matches!(handle.status(), NetTransportStatus::Error(_)) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(handle.status(), NetTransportStatus::Error(_)));
    assert_eq!(handle.share_address(), None);
    handle.stop();
}

#[test]
fn exiting_during_address_cleanup_invalidates_a_connect_reply() {
    let wasm = wat::parse_str(
        r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1)
            (func (export "vera_net_alloc") (param i32) (result i32) (i32.const 32))
            (func (export "vera_net_connect") (param i32 i32) (result i32) (i32.const 0x0ac80001))
            (func (export "vera_net_free") (param i32 i32) (call $exit (i32.const 0)))
        )"#,
    )
    .unwrap();
    let mut handle = NetTransportHandle::spawn(wasm, NetPolicy::default()).unwrap();
    let reply = handle.connect("invite".into()).unwrap();
    assert!(reply.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
    assert!(matches!(handle.status(), NetTransportStatus::Error(_)));
    handle.stop();
}

#[test]
fn the_memory_budget_covers_the_whole_module() {
    let wasm = wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (memory 1)
            (func (export "vera_net_poll") (param i64) (result i32) (i32.const 0))
        )"#,
    )
    .unwrap();
    let policy = NetPolicy {
        max_linear_memory_bytes: 65536,
        ..NetPolicy::default()
    };
    let mut handle = NetTransportHandle::spawn(wasm, policy).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !matches!(handle.status(), NetTransportStatus::Error(_)) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(handle.status(), NetTransportStatus::Error(_)));
    handle.stop();
}

#[test]
#[ignore = "requires a trusted local network mod and a live network connection"]
fn loads_tailcat_wasip1_spike_when_present() {
    let spike = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Mods/tailcat/src/build/net.wasm");
    let bytes = std::fs::read(spike).expect("missing test module");
    let mut handle = NetTransportHandle::spawn(bytes, NetPolicy::default())
        .expect("network module should validate");
    handle.start_host(1234, 1236).unwrap();
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        match handle.status() {
            NetTransportStatus::Ready { share_address } if !share_address.is_empty() => break,
            NetTransportStatus::Error(_) => panic!("transport failed to start"),
            _ => {}
        }
        assert!(Instant::now() < deadline, "transport never published an invitation");
        thread::sleep(Duration::from_millis(10));
    }
    handle.stop();
}

#[test]
#[ignore = "live Tailcat DERP burst diagnostic"]
fn live_two_peer_tailcat_burst_diagnostic() {
    let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Mods/tailcat/net.wasm");
    let bytes = std::fs::read(&wasm_path).expect("Mods/tailcat/net.wasm missing");

    let mut host = NetTransportHandle::spawn(bytes.clone(), NetPolicy::default()).unwrap();
    let mut client = NetTransportHandle::spawn(bytes, NetPolicy::default()).unwrap();

    host.start_host(1234, 1236).unwrap();
    let t0 = std::time::Instant::now();
    let share_addr = loop {
        if let Some(addr) = host.share_address() {
            println!("host ready in {:?} ({} bytes)", t0.elapsed(), addr.len());
            break addr;
        }
        if let NetTransportStatus::Error(e) = host.status() {
            panic!("host error: {e}");
        }
        assert!(t0.elapsed() < Duration::from_secs(45), "host timed out: {:?}", host.status());
        thread::sleep(Duration::from_millis(50));
    };

    let t1 = std::time::Instant::now();
    let conn_rx = client.connect(share_addr).unwrap();
    let host_v4 = conn_rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
    println!("client connect returned {host_v4} in {:?}", t1.elapsed());

    // Wait for client background goroutine to report connected
    let t2 = std::time::Instant::now();
    loop {
        match client.status() {
            NetTransportStatus::Bootstrapping => {}
            NetTransportStatus::Error(e) => panic!("client error: {e}"),
            _ => {}
        }
        // Send a probe packet every 250ms until host receives one
        client.send_datagram(NetDatagram {
            peer: host_v4,
            src_port: 1234,
            dst_port: 1234,
            payload: vec![0xAA; 475],
        });
        if let Some(pkt) = host.recv_datagram() {
            println!(
                "first probe arrived at host in {:?} from {}:{} ({} bytes)",
                t2.elapsed(),
                pkt.peer,
                pkt.src_port,
                pkt.payload.len()
            );
            let client_v4 = pkt.peer;
            // Now test a 32-packet window burst (exactly like VLMP WINDOW_PARTS=32) from host -> client!
            let burst_start = std::time::Instant::now();
            for seq in 0u32..32 {
                let mut payload = vec![0xBB; 475];
                payload[0..4].copy_from_slice(&seq.to_le_bytes());
                assert!(host.send_datagram(NetDatagram {
                    peer: client_v4,
                    src_port: 1234,
                    dst_port: 1234,
                    payload,
                }));
            }
            let mut got = Vec::new();
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            while got.len() < 32 && std::time::Instant::now() < deadline {
                if let Some(p) = client.recv_datagram() {
                    let seq = u32::from_le_bytes(p.payload[0..4].try_into().unwrap());
                    got.push((seq, p.payload.len(), burst_start.elapsed()));
                } else {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            println!(
                "32-packet 475B burst host->client: received {}/32 in {:?}",
                got.len(),
                burst_start.elapsed()
            );
            if let Some(first) = got.first() {
                println!("  first chunk: seq={} len={} at {:?}", first.0, first.1, first.2);
            }
            if let Some(last) = got.last() {
                println!("  last chunk:  seq={} len={} at {:?}", last.0, last.1, last.2);
            }
            assert_eq!(got.len(), 32, "lost packets in 32-packet burst!");
            break;
        }
        assert!(t2.elapsed() < Duration::from_secs(45), "probe never arrived at host");
        thread::sleep(Duration::from_millis(250));
    }
    client.stop();
    host.stop();
}
