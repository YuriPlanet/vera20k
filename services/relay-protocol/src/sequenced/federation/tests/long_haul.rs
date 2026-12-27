//! Two distant relays. Delay and loss are synthetic and affect the links
//! between relays only. Measure merged frames, not rendered client frames.
use super::*;

const BATCHES: u64 = 20;
const PERIOD_MS: u64 = 500;

#[derive(Debug, Default)]
struct Trace {
    worst_merge_ms: [u64; 2],
    longest_gap_ms: [u64; 2],
    frames_sent: usize,
    frame_bytes: usize,
}

fn exercise(delay: [u64; 2], jitter: u64, outage_ms: u64) -> Trace {
    let mut game = Match::new(false);
    game.link_delay_ms = delay;
    for _ in 0..2000 {
        game.step();
    }
    let mut trace = Trace::default();
    let mut pending = [VecDeque::new(), VecDeque::new()];
    let mut last = [game.now; 2];
    let mut arm = [false; 2];
    let mut muted_until = [0; 2];
    for elapsed in 0..(BATCHES + 2) * PERIOD_MS {
        if elapsed % PERIOD_MS == 0 && elapsed / PERIOD_MS < BATCHES {
            let id = elapsed / PERIOD_MS + 1;
            for (side, queue) in pending.iter_mut().enumerate() {
                let frame = game.submit(side, id);
                queue.push_back((frame, game.now));
            }
            // Alternate a short outage on each direction every other batch.
            if id % 2 == 0 {
                arm[(id / 2 % 2) as usize] = true;
            }
        }
        let heads = [game.ordering(0).head, game.ordering(1).head];
        for (side, base) in delay.into_iter().enumerate() {
            game.link_delay_ms[side] =
                base - jitter + (elapsed * 17 + side as u64 * 11) % (2 * jitter + 1);
        }
        game.step_with(|from, now, bytes| {
            if bytes[29] == FRAME_KIND {
                trace.frames_sent += 1;
                trace.frame_bytes += bytes.len();
                assert!(bytes.len() <= MAX_DATAGRAM);
                if arm[from] && bytes[LINK_HEADER + 1] != 0 {
                    arm[from] = false;
                    muted_until[from] = now + outage_ms;
                }
            }
            now >= muted_until[from]
        });
        for side in 0..2 {
            let head = game.ordering(side).head;
            if head > heads[side] {
                trace.longest_gap_ms[side] = trace.longest_gap_ms[side].max(game.now - last[side]);
                last[side] = game.now;
            }
            while pending[side]
                .front()
                .is_some_and(|&(frame, _)| frame <= head)
            {
                let (_, submitted) = pending[side].pop_front().unwrap();
                trace.worst_merge_ms[side] = trace.worst_merge_ms[side].max(game.now - submitted);
            }
        }
    }
    assert!(pending.iter().all(VecDeque::is_empty));
    let a = game.stream(0);
    let b = game.stream(1);
    let common = a.len().min(b.len());
    assert_eq!(a[..common], b[..common]);
    let commands: Vec<_> = a[..common]
        .iter()
        .filter_map(|(.., entry)| *entry)
        .collect();
    for side in 0..2 {
        let ids: Vec<_> = commands
            .iter()
            .filter_map(|&(s, id)| (s == side).then_some(id))
            .collect();
        assert_eq!(ids, (1..=BATCHES).collect::<Vec<_>>());
    }
    trace
}

#[test]
fn distant_relays_keep_both_command_streams_in_order() {
    for delay in [[80, 80], [110, 110], [95, 145]] {
        for (jitter, outage) in [(0, 0), (15, 0), (15, 35), (15, 85)] {
            let trace = exercise(delay, jitter, outage);
            eprintln!("delay={delay:?} jitter={jitter} outage={outage} {trace:?}");
            // A 45 Hz turn takes at most 67 ms. History can also ride
            // the next seal if a copy in the intervening interval is lost.
            let turn = u64::from(turn_ms(45));
            let repair = match outage {
                0 => 0,
                35 => LINK_INTERVAL_MS,
                _ => turn + LINK_INTERVAL_MS,
            };
            for gap in trace.longest_gap_ms {
                assert!(gap <= turn + 2 * jitter + repair + 2, "{trace:?}");
            }
        }
    }
}

#[test]
fn repeat_budget_includes_the_entry_header_and_never_adds_a_datagram() {
    let transmissions = |command: &'static [u8]| {
        let mut game = Match::new(false);
        game.command = command;
        game.link_delay_ms = [110; 2];
        for _ in 0..2000 {
            game.step();
        }
        game.submit(0, 1);
        let mut frames = Vec::new();
        for _ in 0..500 {
            game.step_with(|from, now, bytes| {
                if from == 0 && bytes[29] == FRAME_KIND {
                    frames.push(now);
                }
                true
            });
        }
        (frames, game.carried[0].len())
    };
    let (at_limit, copies) = transmissions(&[7; PIGGYBACK_BYTES - ENTRY_HEADER]);
    let (above_limit, originals) = transmissions(&[7; PIGGYBACK_BYTES + 1 - ENTRY_HEADER]);
    assert_eq!(at_limit, above_limit);
    assert_eq!(originals, LINK_COPIES);
    assert_eq!(copies, originals + 4);
}

#[test]
fn repeats_use_only_existing_frames_and_do_not_restart_the_timeout() {
    let mut game = Match::new(false);
    while game.ordering(0).sealed < 10 {
        game.step();
    }
    game.submit(0, 1);
    for _ in 0..500 {
        game.step();
        game.links.retain(|(_, to, _)| *to != 1);
    }
    let sent = &game.carried[0];
    let timeout = 2 * LINK_MS + RESEND_MARGIN_MS;
    assert_eq!(sent[1], sent[0]);
    assert_eq!(sent[2] - sent[0], FAST_INTERVAL_MS);
    assert!((66..=67).contains(&(sent[3] - sent[0])));
    assert!((100..150).contains(&(sent[4] - sent[0])));
    assert!((132..=134).contains(&(sent[5] - sent[0])));
    assert_eq!(sent[6] - sent[0], timeout);

    let mut nearby = Match::new(false);
    nearby.link_delay_ms = [40; 2];
    nearby.play();
    for _ in 0..500 {
        nearby.step();
    }
    assert_eq!(nearby.carried.map(|v| v.len()), [LINK_COPIES; 2]);
}

pub(super) fn test_body(first: u64, count: u8, seal: u32) -> Vec<u8> {
    let mut body = Header {
        first,
        count,
        sealed: seal,
        setup: Some(Setup::default()),
        ..Header::default()
    }
    .encode(&[]);
    for i in 0..count {
        let id = first + u64::from(i) + 1;
        body.extend_from_slice(&(id as u32).to_le_bytes());
        body.push(0);
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.push(7);
    }
    body
}

#[test]
fn closing_a_gap_drains_overlaps_and_empty_seals_without_replaying_feedback() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    for (first, count, seal) in [(4, 0, 9), (2, 2, 4), (2, 1, 3), (1, 2, 3), (1, 2, 3)] {
        fed.receive_frame(
            0,
            &test_body(first, count, seal),
            room.ordering.as_mut(),
            Some(20),
        )
        .unwrap();
    }
    assert_eq!(fed.links[0].pending_frames.len(), 3);
    assert_eq!(fed.links[0].inbox_next, 0);
    assert_eq!(fed.links[0].sealed, 0);
    assert!(room.ordering.as_ref().unwrap().pending.is_empty());
    let mut first = test_body(0, 1, 1);
    let setup_end = Header::read(&first, false).unwrap().len();
    first[setup_end - 32..setup_end].fill(5);
    fed.receive_frame(0, &first, room.ordering.as_mut(), Some(30))
        .unwrap();
    let link = &fed.links[0];
    assert!(link.pending_frames.is_empty());
    assert_eq!((link.inbox_next, link.sealed), (4, 9));
    assert_eq!(link.agreement, [5; 32]);
    assert_eq!(room.ordering.as_ref().unwrap().sources[0].pending, 4);
}

#[test]
fn full_reorder_window_preserves_accepted_entries_and_rejects_bad_bodies() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let mut bad = test_body(1, 1, 2);
    bad.pop();
    assert_eq!(
        fed.receive_frame(0, &bad, room.ordering.as_mut(), Some(25)),
        Err(RelayError::Malformed)
    );
    assert!(fed.links[0].pending_frames.is_empty());
    for i in 1..=REORDER_LIMIT as u64 + 1 {
        fed.receive_frame(
            0,
            &test_body(i, 1, i as u32 + 1),
            room.ordering.as_mut(),
            Some(30),
        )
        .unwrap();
    }
    assert_eq!(fed.links[0].pending_frames.len(), REORDER_LIMIT);
    fed.receive_frame(0, &test_body(0, 1, 1), room.ordering.as_mut(), Some(40))
        .unwrap();
    assert_eq!(fed.links[0].inbox_next, REORDER_LIMIT as u64 + 1);
    assert!(fed.links[0].pending_frames.is_empty());
}

fn running_view(sealed: u32) -> LinkView {
    LinkView {
        allow_extra_history: true,
        ready: 3,
        agreement: [7; 32],
        cancelled: false,
        adjudicated_flags: 0,
        starts_at: Some(5),
        sealed,
        paces: vec![],
        checksums: vec![],
        silence: vec![],
        behind: 0,
    }
}

#[test]
fn ordinary_history_recovers_both_batches_after_a_burst() {
    // Regression for WAN seed 229. Two consecutive commands assigned to
    // the same frame weigh 85 + 115 bytes before compression. Lose both
    // copies and the first refresh, then deliver only the following seal.
    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    fed.links[0].sealed = 3;
    fed.links[0].samples.push((220, 0));
    for (id, count) in [(1, 10), (2, 16)] {
        let ids = (1..=count).collect::<Vec<_>>();
        fed.contribute(1, 0, id, &compression::mission(&ids, false, 72064));
    }
    assert_eq!(fed.outbox[0].original_len, 85);
    assert_eq!(fed.outbox[1].original_len, 115);
    let start = running_view(3);
    assert_eq!(fed.frames(&start, 100).len(), LINK_COPIES);
    assert_eq!(fed.frames(&start, 136).len(), 1);
    let packets = fed.frames(&running_view(6), 166);
    assert_eq!(packets.len(), 1);
    assert_eq!(fed.links[0].flights.front(), Some(&(2, 100)));
    let bytes = &packets[0].bytes;
    let payload = &bytes[LINK_HEADER..bytes.len() - MAC_LEN];
    let h = Header::read(payload, false).unwrap();
    assert_eq!((h.first, h.count, h.sealed), (0, 2, 6));

    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let receiver = room.federation.as_mut().unwrap();
    receiver
        .receive_frame(0, payload, room.ordering.as_mut(), Some(288))
        .unwrap();
    assert_eq!(receiver.links[0].inbox_next, 2);
    assert!(receiver.links[0].pending_frames.is_empty());
}

#[test]
fn ordinary_history_checks_each_entry_and_the_whole_suffix() {
    let repeat = |sizes: &[usize], age: u64, allow, ack, sack| {
        let mut game = Match::new(false);
        let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
        let fed = room.federation.as_mut().unwrap();
        fed.links[0].sealed = 3;
        fed.links[0].samples.push((220, 0));
        for (i, &size) in sizes.iter().enumerate() {
            fed.contribute(1, 0, 1 + i as u64, &vec![7; size - ENTRY_HEADER]);
        }
        assert_eq!(fed.frames(&running_view(3), 100).len(), LINK_COPIES);
        fed.links[0]
            .receipts
            .acknowledge(ack, sack, sizes.len() as u64)
            .unwrap();
        let mut view = running_view(6);
        view.allow_extra_history = allow;
        let packets = fed.frames(&view, 100 + age);
        assert_eq!(packets.len(), 1);
        let b = &packets[0].bytes;
        let h = Header::read(&b[LINK_HEADER..b.len() - MAC_LEN], false).unwrap();
        (h.first, h.count)
    };
    assert_eq!(repeat(&[150, 150], 149, true, 0, 0), (0, 2));
    assert_eq!(repeat(&[150, 150], 150, true, 0, 0), (2, 0));
    assert_eq!(repeat(&[150, 150], 67, false, 0, 0), (1, 1));
    assert_eq!(repeat(&[150, 150], 67, true, 1, 0), (1, 1));
    assert_eq!(repeat(&[150, 150], 67, true, 0, 1), (2, 0));
    assert_eq!(repeat(&[151, 40], 67, true, 0, 0), (1, 1));
    assert_eq!(repeat(&[40, 151], 67, true, 0, 0), (2, 0));
    assert_eq!(repeat(&[100, 100, 100], 67, true, 0, 0), (0, 3));
    assert_eq!(repeat(&[101, 100, 100], 67, true, 0, 0), (1, 2));
}

#[test]
fn ordinary_history_spends_only_the_space_after_fresh_entries() {
    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    fed.links[0].sealed = 3;
    fed.links[0].samples.push((220, 0));
    for id in 1..=2 {
        fed.contribute(1, 0, id, &[7; 150 - ENTRY_HEADER]);
    }
    assert_eq!(fed.frames(&running_view(3), 100).len(), LINK_COPIES);
    // Leave room for only the newer half of the 300-byte history.
    let available = FRAME_ENTRY_BYTES - 150;
    let first = available / 2;
    fed.contribute(4, 0, 3, &vec![7; first - ENTRY_HEADER]);
    fed.contribute(4, 0, 4, &vec![7; available - first - ENTRY_HEADER]);
    let new = fed.frames(&running_view(6), 167);
    assert_eq!(new.len(), LINK_COPIES);
    for packet in new {
        let b = &packet.bytes;
        assert!(b.len() <= MAX_DATAGRAM);
        let h = Header::read(&b[LINK_HEADER..b.len() - MAC_LEN], false).unwrap();
        assert_eq!((h.first, h.count, h.sealed), (1, 3, 6));
    }
}

#[test]
fn pressure_trims_older_history_only_on_fresh_packets_with_expanded_history() {
    let repeat = |age: u64, fresh: bool, pressure: bool, expand: bool| {
        let mut game = Match::new(false);
        let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
        let fed = room.federation.as_mut().unwrap();
        let link = &mut fed.links[0];
        link.samples.push((220, 0));
        link.sealed = 3;
        if pressure {
            link.limit_history(100, 220);
        }
        for id in 1..=2 {
            fed.contribute(1, 0, id, &[7; 100 - ENTRY_HEADER]);
        }
        assert_eq!(fed.frames(&running_view(3), 100).len(), LINK_COPIES);
        if fresh {
            fed.contribute(4, 0, 3, &[7; 100 - ENTRY_HEADER]);
        }
        let mut view = running_view(6);
        view.allow_extra_history = expand;
        let packets = fed.frames(&view, 100 + age);
        assert_eq!(packets.len(), if fresh { LINK_COPIES } else { 1 });
        assert_eq!(fed.links[0].flights.front(), Some(&(2, 100)));
        let b = &packets[0].bytes;
        let h = Header::read(&b[LINK_HEADER..b.len() - MAC_LEN], false).unwrap();
        assert_eq!(h.sealed, 6);
        (h.first, h.count)
    };
    assert_eq!(repeat(107, true, true, true), (0, 3));
    assert_eq!(repeat(108, true, true, true), (2, 1));
    assert_eq!(repeat(108, false, true, true), (0, 2));
    assert_eq!(repeat(149, false, true, true), (0, 2));
    assert_eq!(repeat(150, false, true, true), (2, 0));
    assert_eq!(repeat(108, true, false, true), (0, 3));
    assert_eq!(repeat(108, true, true, false), (1, 2));
}

#[test]
fn constrained_history_completes_the_frame_at_the_budget_boundary() {
    // The usual 150 bytes hold only the last record. Keep the two records
    // of frame 2 together even while dropping frame 1 from the extension.
    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let link = &mut fed.links[0];
    link.samples.push((220, 0));
    link.sealed = 3;
    link.limit_history(100, 220);
    for (id, frame) in [(1, 1), (2, 2), (3, 2)] {
        fed.contribute(frame, 0, id, &[7; 100 - ENTRY_HEADER]);
    }
    assert_eq!(fed.frames(&running_view(3), 470).len(), LINK_COPIES);
    for (now, seal, first, count) in [(539, 6, 1, 2), (540, 9, 0, 3)] {
        let packets = fed.frames(&running_view(seal), now);
        assert_eq!(packets.len(), 1);
        let b = &packets[0].bytes;
        let h = Header::read(&b[LINK_HEADER..b.len() - MAC_LEN], false).unwrap();
        assert_eq!((h.first, h.count), (first, count));
    }
}

#[test]
fn history_pressure_needs_stalled_feedback_or_a_repeated_repair() {
    let feedback = |age: u64, rise: u64, ack: u64| {
        let mut game = Match::new(false);
        let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
        let fed = room.federation.as_mut().unwrap();
        let link = &mut fed.links[0];
        link.samples.push((220, 0));
        link.flights.push_back((2, 1000 - age));
        link.sent_next = 2;
        let body = Header {
            ack,
            sent: 850,
            echo: 1000 - 220 - rise,
            ..Header::default()
        }
        .encode(&[]);
        fed.receive_frame(0, &body, None, Some(1000)).unwrap();
        fed.links[0].same_frame_until
    };
    assert_eq!(feedback(219, 64, 0), 0);
    assert_eq!(feedback(220, 63, 0), 0);
    assert_eq!(feedback(220, 64, 1), 0);
    assert_eq!(feedback(220, 64, 0), 1440);

    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    fed.links[0].samples.push((220, 0));
    fed.links[0].sealed = 3;
    fed.contribute(1, 0, 1, &[7; 40]);
    let view = running_view(3);
    for now in [100, 420, 740] {
        assert_eq!(fed.frames(&view, now).len(), LINK_COPIES);
        let link = &fed.links[0];
        assert_eq!(link.flights.front(), Some(&(1, now)));
        assert_eq!(link.same_frame_until, if now == 740 { 1180 } else { 0 });
    }
}

#[test]
fn large_history_reuses_one_refresh_and_keeps_the_retry_deadline() {
    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    fed.links[0].sealed = 3;
    fed.links[0].samples.push((220, 0));
    fed.links[0].large_repeat.loss_until = 10_000;
    let frame = |packet: &ForwardDatagram| {
        let bytes = &packet.bytes;
        assert!(bytes.len() <= MAX_DATAGRAM);
        Header::read(&bytes[LINK_HEADER..bytes.len() - MAC_LEN], false).unwrap()
    };
    // The first flight establishes the loaded-link observation window.
    fed.contribute(1, 0, 1, &[7; 240]);
    let start = running_view(3);
    assert_eq!(fed.frames(&start, 100).len(), LINK_COPIES);
    assert_eq!(
        frame(&fed.frames(&start, 100 + FAST_INTERVAL_MS)[0]).count,
        0
    );
    fed.links[0].receipts.acknowledge(1, 0, 1).unwrap();

    // The two entries fit together. Send just one additional copy of each,
    // in the scheduled FRAME, even if all three transmissions go missing.
    let now = 100 + REFRESH_HOLD_MS;
    let view = running_view(6);
    fed.contribute(4, 0, 2, &[7; 240]);
    fed.contribute(4, 0, 3, &[8; 240]);
    let initial = fed.frames(&view, now);
    assert_eq!(initial.len(), LINK_COPIES);
    assert_eq!(frame(&initial[0]).count, 2);
    assert!(fed.frames(&view, now + FAST_INTERVAL_MS - 1).is_empty());
    let refresh = fed.frames(&view, now + FAST_INTERVAL_MS);
    assert_eq!(refresh.len(), 1);
    let h = frame(&refresh[0]);
    assert_eq!((h.first, h.count, h.sealed), (1, 2, 6));
    assert_eq!(
        frame(&fed.frames(&view, now + 2 * FAST_INTERVAL_MS)[0]).count,
        0
    );
    let due = now + 220 + RESEND_MARGIN_MS;
    let retry = fed.frames(&view, due);
    assert_eq!(retry.len(), LINK_COPIES);
    assert_eq!(frame(&retry[0]).count, 2);
    assert_eq!(
        frame(&fed.frames(&view, due + FAST_INTERVAL_MS)[0]).count,
        0
    );
}

#[test]
fn compression_changes_repeat_cost_without_demoting_a_large_flight() {
    let mut game = Match::new(false);
    let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    fed.links[0].sealed = 3;
    fed.links[0].samples.push((220, 0));
    // Their compressed bodies look small, but the original sizes still
    // require the large repeat path and consume its credit together.
    for (id, ids) in [
        (
            1,
            (0..44).map(|i| 500 + (i * 997) % 8000).collect::<Vec<_>>(),
        ),
        (2, (0..44).map(|i| 500 + i * 3 + i % 2).collect::<Vec<_>>()),
    ] {
        fed.contribute(1, 0, id, &compression::mission(&ids, false, 72064));
    }
    let bytes = fed.outbox.iter().map(|e| e.wire.len()).sum::<usize>();
    assert!(
        fed.outbox
            .iter()
            .all(|e| e.original_len == 255 && e.wire.len() <= PIGGYBACK_BYTES)
    );
    assert!(bytes > PIGGYBACK_BYTES);
    let view = running_view(3);
    let now = 100;
    assert_eq!(fed.frames(&view, now).len(), LINK_COPIES);
    let budget = &mut fed.links[0].large_repeat;
    budget.loss_until = 1000;
    budget.resume_at = 0;
    let read = |packets: Vec<ForwardDatagram>| {
        assert_eq!(packets.len(), 1);
        let b = &packets[0].bytes;
        Header::read(&b[LINK_HEADER..b.len() - MAC_LEN], false).unwrap()
    };
    let h = read(fed.frames(&view, now + FAST_INTERVAL_MS));
    assert_eq!((h.first, h.count), (0, 2));
    assert_eq!(
        fed.links[0].large_repeat.paid_until,
        now + FAST_INTERVAL_MS + (bytes as u64 * 1000).div_ceil(LARGE_REPEAT_BYTES_PER_SECOND)
    );
    assert_eq!(read(fed.frames(&view, now + 2 * FAST_INTERVAL_MS)).count, 0);
}

#[test]
fn optional_history_respects_receipts_room_capacity_and_link_conditions() {
    let check = |rtt, loss_until, resume_at, allow, ack, sack| {
        let mut game = Match::new(false);
        let room = game.relays[0].rooms.get_mut(&[5; 16]).unwrap();
        let fed = room.federation.as_mut().unwrap();
        fed.links[0].samples.push((rtt, 0));
        fed.links[0].sealed = 3;
        let mut view = running_view(3);
        view.allow_extra_history = allow;
        fed.contribute(1, 0, 1, &[1; 240]);
        fed.contribute(2, 0, 2, &[2; 240]);
        fed.frames(&view, 100);
        let link = &mut fed.links[0];
        link.large_repeat.loss_until = loss_until;
        link.large_repeat.resume_at = resume_at;
        link.receipts.acknowledge(ack, sack, 2).unwrap();
        // A new seal is due even if all work was acknowledged.
        view.sealed = 6;
        let packets = fed.frames(&view, 167);
        assert_eq!(packets.len(), 1);
        let bytes = &packets[0].bytes;
        let h = Header::read(&bytes[LINK_HEADER..bytes.len() - MAC_LEN], false).unwrap();
        (h.first, h.count)
    };
    assert_eq!(check(220, 500, 0, true, 1, 0), (1, 1));
    for (rtt, until, resume, allow, ack, sack) in [
        (220, 500, 0, true, 2, 0),
        (220, 500, 0, true, 0, 1),
        (220, 500, 0, false, 0, 0),
        (220, 167, 0, true, 0, 0),
        (220, 500, 200, true, 0, 0),
        (99, 500, 0, true, 0, 0),
    ] {
        assert_eq!(check(rtt, until, resume, allow, ack, sack), (2, 0));
    }
}

#[test]
fn large_history_never_crowds_new_work_or_splits_a_refresh() {
    let mut game = Match::new(false);
    let fed = game.relays[0]
        .rooms
        .get_mut(&[5; 16])
        .unwrap()
        .federation
        .as_mut()
        .unwrap();
    fed.links[0].samples.push((220, 0));
    fed.links[0].sealed = 3;
    fed.contribute(1, 0, 1, &[1; 240]);
    fed.frames(&running_view(3), 100);
    fed.links[0].large_repeat.loss_until = 1000;
    fed.links[0].large_repeat.resume_at = 0;
    // The ordinary first send takes two datagrams plus their twins.
    // Only the last two entries fit together on the next empty FRAME.
    let view = running_view(6);
    for id in 2..=5 {
        fed.contribute(4, 0, id, &[2; 240]);
    }
    let originals = fed.frames(&view, 167);
    assert_eq!(originals.len(), 2 * LINK_COPIES);
    let header = |d: &ForwardDatagram| {
        assert!(d.bytes.len() <= MAX_DATAGRAM);
        Header::read(&d.bytes[LINK_HEADER..d.bytes.len() - MAC_LEN], false).unwrap()
    };
    assert_eq!(header(&originals[0]).first, 1);
    let refresh = fed.frames(&view, 167 + FAST_INTERVAL_MS);
    assert_eq!(refresh.len(), 1);
    let h = header(&refresh[0]);
    assert_eq!((h.first, h.count, h.sealed), (3, 2, 6));
}

#[test]
fn delayed_history_credit_is_bounded_even_after_a_long_idle_period() {
    let mut budget = LargeRepeat::default();
    for now in [0, 60_000] {
        assert!(budget.spend(now, 500));
        assert!(budget.spend(now, 500));
        assert!(!budget.spend(now, 500));
        assert!(budget.spend(now + 2, 500));
        assert!(!budget.spend(now + 2, 1));
    }
}

#[test]
fn a_new_cumulative_ack_shortens_only_the_next_refresh_interval() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let view = running_view(3);
    assert_eq!(fed.frames(&view, 100).len(), 1);
    let first = test_body(0, 1, 1);
    fed.receive_frame(0, &first, room.ordering.as_mut(), Some(120))
        .unwrap();
    let due = 100 + FAST_INTERVAL_MS;
    assert!(fed.frames(&view, due - 1).is_empty());
    let packets = fed.frames(&view, due);
    assert_eq!(packets.len(), 1);
    let bytes = &packets[0].bytes;
    let ack = Header::read(&bytes[LINK_HEADER..bytes.len() - MAC_LEN], false).unwrap();
    assert_eq!((ack.ack, ack.sealed, ack.count), (1, 3, 0));
    assert_eq!(ack.flags & REQUEST_REFRESH, 0);

    // A new seal can carry the ACK sooner and cancels the extra refresh.
    let now = due + 10;
    let second = test_body(1, 1, 2);
    fed.receive_frame(0, &second, room.ordering.as_mut(), Some(now))
        .unwrap();
    let next = running_view(6);
    let packets = fed.frames(&next, now);
    assert_eq!(packets.len(), 1);
    let bytes = &packets[0].bytes;
    let ack = Header::read(&bytes[LINK_HEADER..bytes.len() - MAC_LEN], false).unwrap();
    assert_eq!((ack.ack, ack.sealed), (2, 6));
    fed.receive_frame(0, &second, room.ordering.as_mut(), Some(now + 1))
        .unwrap();
    assert!(fed.frames(&next, now + FAST_INTERVAL_MS).is_empty());
    assert_eq!(fed.frames(&next, now + IDLE_INTERVAL_MS).len(), 1);
}

#[test]
fn selective_feedback_repairs_only_missing_entries_across_disjoint_holes() {
    let mut game = Match::new(false);
    let [a, b] = &mut game.relays;
    let a = a
        .rooms
        .get_mut(&[5; 16])
        .unwrap()
        .federation
        .as_mut()
        .unwrap();
    let b = b.rooms.get_mut(&[5; 16]).unwrap();
    let receiver = b.federation.as_mut().unwrap();
    let view = running_view(4);
    for id in 1..=4 {
        a.contribute(id, 0, u64::from(id), &[1; ORDERING_BATCH_CAPACITY]);
    }
    let originals = a.frames(&view, 10);
    assert_eq!(originals.len(), 4 * LINK_COPIES);
    for d in originals.iter().skip(LINK_COPIES).step_by(2 * LINK_COPIES) {
        receiver
            .receive_frame(
                0,
                &d.bytes[LINK_HEADER..d.bytes.len() - MAC_LEN],
                b.ordering.as_mut(),
                Some(40),
            )
            .unwrap();
    }
    assert_eq!(receiver.links[0].selective(), 0b101);
    let report = receiver.frames(&view, 50).remove(0).bytes;
    a.receive_frame(
        0,
        &report[LINK_HEADER..report.len() - MAC_LEN],
        None,
        Some(80),
    )
    .unwrap();
    assert_eq!(a.links[0].receipts.bits, 0b101);
    let repairs = a.frames(&view, 1000);
    assert_eq!(repairs.len(), 2 * LINK_COPIES);
    for (n, d) in repairs.iter().step_by(LINK_COPIES).enumerate() {
        let bytes = &d.bytes[LINK_HEADER..d.bytes.len() - MAC_LEN];
        assert_eq!(Header::read(bytes, false).unwrap().first, 2 * n as u64);
        receiver
            .receive_frame(0, bytes, b.ordering.as_mut(), Some(1030))
            .unwrap();
    }
    assert_eq!(receiver.links[0].inbox_next, 4);
    assert_eq!(receiver.links[0].sealed, 4);
    assert_eq!(receiver.links[0].selective(), 0);
    assert_eq!(a.outbox.len(), 4);
    let ack = receiver.frames(&view, 1100).remove(0).bytes;
    a.receive_frame(0, &ack[LINK_HEADER..ack.len() - MAC_LEN], None, Some(1150))
        .unwrap();
    a.frames(&view, 1200);
    assert!(a.outbox.is_empty());
}

#[test]
fn one_way_loss_temporarily_refreshes_both_directions_on_an_idle_link() {
    fn count(game: &mut Match, duration: usize, omit: bool) -> [usize; 2] {
        let mut frames = [0; 2];
        for _ in 0..duration {
            game.step_with(|from, _, packet| {
                if packet[29] != FRAME_KIND {
                    return true;
                }
                let body = &packet[LINK_HEADER..packet.len() - MAC_LEN];
                let header = Header::read(body, false).unwrap();
                assert!(header.setup.is_none() && header.count == 0);
                assert_eq!(body.len(), header.len());
                assert!(body.len() <= 16);
                frames[from] += 1;
                !(omit && from == 0 && frames[from] == 2)
            });
        }
        frames
    }
    let mut game = Match::new(false);
    for _ in 0..2500 {
        game.step();
    }
    assert_eq!(count(&mut game, 1000, false), [15, 15]);
    let extra = count(&mut game, 1500, true);
    assert!(extra.iter().all(|&n| n > 30), "{extra:?}");
    count(&mut game, 4500, false);
    assert_eq!(count(&mut game, 1000, false), [15, 15]);
}

#[test]
fn a_fresh_ack_carries_progress_through_three_lost_seals_without_prior_loss() {
    let mut game = Match::new(false);
    game.link_delay_ms = [110; 2];
    while game.ordering(0).sealed < 132 {
        assert!(game.now < 5000);
        game.step();
    }
    assert_eq!(game.submit(0, 1), 133);
    // Reproduce the three lost first transmissions from WAN seed 34 on
    // an otherwise clean link. No earlier feedback can request refresh.
    let mut drops = [135, 138, 141].into_iter().peekable();
    let mut advances = vec![];
    for _ in 0..600 {
        let before = game.ordering(0).head;
        game.step_with(|from, _, bytes| {
            if from == 1 && bytes[29] == FRAME_KIND {
                let h = Header::read(&bytes[LINK_HEADER..bytes.len() - MAC_LEN], false).unwrap();
                if drops.next_if_eq(&h.sealed).is_some() {
                    assert_eq!(h.count, 0);
                    return false;
                }
            }
            true
        });
        let head = game.ordering(0).head;
        if head > before && head >= 132 {
            advances.push((head, game.now));
        }
    }
    assert!(drops.next().is_none());
    assert_eq!(advances[0].0, 132);
    assert!(advances[1].1 - advances[0].1 < 200, "{advances:?}");
    for relay in 0..2 {
        let orders: Vec<_> = game
            .stream(relay)
            .into_iter()
            .filter_map(|(.., entry)| entry)
            .collect();
        assert_eq!(orders, [(0, 1)]);
    }
}

#[test]
fn malformed_combined_silence_report_cannot_mutate_either_field() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let ordering = room.ordering.as_mut().unwrap();
    let before = ordering.sources[0].heard_ms;
    let mut body = vec![1, 0, 0, 0, 0, 0];
    assert!(fed.receive_silence(0, &body, ordering, 8000).is_err());
    body.extend_from_slice(&2u32.to_le_bytes());
    assert!(fed.receive_silence(0, &body, ordering, 8000).is_err());
    assert_eq!(ordering.sources[0].heard_ms, before);
    assert_eq!(fed.links[0].behind, 0);
    assert!(!fed.links[0].reports_silence);
}

#[test]
fn rejected_frames_cannot_change_link_state_or_retire_unsent_work() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    let ordering = room.ordering.as_mut().unwrap();
    ordering.head = 3;
    let impossible_ack = Header {
        ack: 1,
        sent: 7,
        ..Header::default()
    }
    .encode(&[]);
    let impossible_sack = Header {
        sack: 1,
        sent: 7,
        ..Header::default()
    }
    .encode(&[]);
    let mut overflow = Header {
        first: u64::MAX,
        count: 1,
        sent: 7,
        ..Header::default()
    }
    .encode(&[]);
    let stale = test_body(0, 1, 1);
    overflow.extend_from_slice(&stale[Header::read(&stale, false).unwrap().len()..]);
    for body in [impossible_ack, impossible_sack, overflow, stale] {
        assert_eq!(
            fed.receive_frame(0, &body, Some(ordering), Some(100)),
            Err(RelayError::Malformed)
        );
        let link = &fed.links[0];
        assert!(link.echo.is_none() && link.pending_frames.is_empty());
        assert_eq!(
            (
                link.receipts.next,
                link.receipts.bits,
                link.inbox_next,
                link.sealed
            ),
            (0, 0, 0, 0)
        );
    }
}

#[test]
fn rtt_excursion_requests_refresh_without_a_loss_or_a_fixed_playout_delay() {
    let mut game = Match::new(false);
    let room = game.relays[1].rooms.get_mut(&[5; 16]).unwrap();
    let fed = room.federation.as_mut().unwrap();
    // Echo delay is subtracted before comparing RTTs.
    for (i, rtt) in [
        200,
        200 + RTT_EXCURSION_MS,
        201 + RTT_EXCURSION_MS,
        200 + HISTORY_RTT_RISE_MS,
        201 + HISTORY_RTT_RISE_MS,
    ]
    .into_iter()
    .enumerate()
    {
        let now = 1000 + i as u64 * 67;
        let h = Header {
            sent: now - 100,
            echo: now - rtt - 40,
            hold: 40,
            sealed: 1 + i as u32,
            ..Header::default()
        };
        fed.receive_frame(0, &h.encode(&[]), room.ordering.as_mut(), Some(now))
            .unwrap();
        assert_eq!(fed.links[0].sealed, h.sealed);
        assert_eq!(fed.links[0].request_until > now, i >= 2);
        assert_eq!(fed.links[0].large_repeat.loss_until, 0);
        assert_eq!(fed.links[0].large_repeat.resume_at > now, i == 4);
    }
}
