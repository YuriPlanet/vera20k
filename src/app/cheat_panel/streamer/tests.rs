use super::super::{HitTarget, PanelButton, PanelRect};
use super::feed::{Feed, Gift};
use super::*;
use winit::event::MouseButton;

fn example() -> Streamer {
    Streamer {
        available: true,
        initialized: true,
        rows: presets::starter_set(),
        players: vec!["Soviet".into(), "Other".into()],
        waypoints: vec![None, Some(0), Some(1)],
        feed: Some(Feed::default()),
        ..Default::default()
    }
}

fn rose(now: Instant) -> Gift {
    Gift {
        name: "Rose".into(),
        id: Some(5655),
        repeats: 1,
        received: now,
    }
}

#[test]
fn viewer_gifts_throttle_expire_pause_and_prefer_explicit_ids() {
    let now = Instant::now();
    let mut stream = example();
    stream.rows.push(Preset {
        gift: "#5655".into(),
        unit: "HTNK".into(),
        count: 3,
        player: 1,
        waypoint: Some(1),
    });
    let feed = stream.feed.clone().unwrap();
    {
        let mut inbox = feed.lock().unwrap();
        inbox.connected = true;
        inbox.gifts.push_back(Gift {
            repeats: u16::MAX,
            ..rose(now)
        });
        inbox.gifts.extend((0..LIMIT + 1).map(|_| rose(now)));
    }
    let first = stream.poll(now, false).1.unwrap();
    assert_eq!(first.target_house.as_deref(), Some("Soviet"));
    assert_eq!(
        (first.unit.as_str(), first.waypoint, first.count),
        ("HTNK", Some(1), 50)
    );
    assert_eq!(stream.dropped, 2);
    assert!(
        stream
            .poll(now + GAP - Duration::from_millis(1), false)
            .1
            .is_none()
    );
    assert_eq!(stream.poll(now + GAP, false).1.unwrap().count, 3);
    assert!(stream.poll(now + MAX_DELAY + GAP, false).1.is_none());
    assert_eq!(stream.dropped as usize, LIMIT);
    assert!(stream.pending.is_empty());
    feed.lock().unwrap().gifts.push_back(rose(now));
    stream.set_paused(true);
    stream.set_paused(false);
    assert!(stream.poll(now, false).1.is_none());
    feed.lock().unwrap().gifts.push_back(rose(now));
    assert!(stream.poll(now, true).1.is_none());
    assert!(stream.poll(now, false).1.is_none());
    feed.lock().unwrap().closed = true;
    assert!(stream.poll(now, false).1.is_none());
    assert!(!stream.running());
}

#[test]
fn viewer_gifts_saved_rules_round_trip_without_names_or_session_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("StreamerGifts.json");
    let mut s = example();
    s.path = Some(path.clone());
    s.select(None);
    let mut p = s.rows[0].clone();
    p.gift = "rose".into();
    assert_eq!(s.store(Some(p.clone())), Err("VERA:StreamDuplicate"));
    assert!(!path.exists());
    p.gift = "心".into();
    p.player = 1;
    p.waypoint = Some(1);
    s.store(Some(p.clone())).unwrap();
    assert_eq!(presets::load(&path).unwrap(), s.rows);
    let code = p.code().unwrap();
    assert!(!code.contains("Soviet"));
    assert_eq!(Preset::from_code(&code), Some(p));
    assert!(Preset::from_code(&code.replace("\"count\":5", "\"count\":51")).is_none());
    assert!(Preset::from_code(&code.replace("\"player\":1", "\"player\":9999")).is_none());
    assert!(Preset::from_code(&code.replace("{", "{\"url\":\"none\",")).is_none());
    s.store(None).unwrap();
    assert_eq!(presets::load(&path).unwrap(), presets::starter_set());
    crate::util::file_system::write_regular_atomic(&path, b"[]").unwrap();
    assert!(presets::load(&path).unwrap().is_empty());
    crate::util::file_system::write_regular_atomic(&path, b"{bad").unwrap();
    assert!(presets::load(&path).is_err());
}

#[test]
fn viewer_gifts_dock_and_console_slots_are_disjoint_and_help_is_independent() {
    let mut panel = CheatPanelState::new();
    panel.set_admitted(true);
    panel.allow_streamer(true);
    let viewport = PanelRect::new(0., 0., 856., 736.);
    for strip in [Some(PanelRect::new(340., 736., 156., 32.)), None] {
        panel.set_console_strip(strip, viewport, 1.);
        let dock = panel.layout().dock.unwrap();
        for (rect, expected) in [
            (dock.gifts, HitTarget::ViewerGifts),
            (dock.tools, HitTarget::Tools),
        ] {
            let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
            assert_eq!(panel.data.hit_test(x, y), Some(expected));
            assert!(panel.pointer_button(x, y, MouseButton::Left, true).0);
            assert!(panel.pointer_button(x, y, MouseButton::Left, false).0);
            assert!(panel.is_open());
            assert_eq!(
                panel.active_tab() == CheatTab::Streamer,
                expected == HitTarget::ViewerGifts
            );
            assert!(panel.key_escape());
        }
    }
    panel.enable_cheats(false);
    assert!(!panel.toggle_open());
    panel.data.activate(HitTarget::ViewerGifts);
    let mut clip = OsClipboard::default();
    let dir = tempfile::tempdir().unwrap();
    panel.prepare_streamer(
        Some(dir.path()),
        &mut clip,
        || vec!["Soviet".into()],
        |n| n <= 1,
    );
    let layout = panel.layout();
    let ui = Layout::new(&layout);
    let click = |panel: &mut CheatPanelState, b| {
        let rect = ui.button(b);
        let t = panel.data.hit_test(rect.x + 4., rect.y + 4.).unwrap();
        assert_eq!(t, HitTarget::Button(PanelButton::Stream(b)));
        panel.data.activate(t)
    };
    click(&mut panel, Button::Activity);
    let field = ui.field(Field::Gift);
    assert!(panel.data.hit_test(field.x + 3., field.y + 3.).is_none());
    click(&mut panel, Button::Presets);
    click(&mut panel, Button::New);
    assert!(panel.is_typing());
    assert!(panel.data.insert_text("Rose"));
    assert_eq!(panel.data.streamer.edit.gift, "Rose");
    panel.data.streamer = example();
    panel.data.streamer.connected = true;
    let pause = panel.layout().dock.unwrap().pause;
    let hit = panel.data.hit_test(pause.x + 5., pause.y + 5.).unwrap();
    assert_eq!(hit, HitTarget::QuickPause(false));
    panel.data.activate(hit);
    assert!(panel.data.streamer.paused);
    panel.reset_for_new_match();
    assert!(!panel.gifts_enabled() && !panel.data.streamer.running());
}

#[test]
fn viewer_gifts_unavailable_players_and_mod_ids_never_change_the_recipient_or_unit() {
    let s = example();
    let others = [SpawnHouseEntry {
        house_key: "Other".into(),
        is_local: false,
        display_name: "Computer".into(),
        color_rgb: [0; 3],
    }];
    assert!(s.player(1, &others).is_none());
    assert_eq!(s.player(2, &others).unwrap().house_key, "Other");
    let other_unit = SpawnCatalogEntry {
        id: "E1X".into(),
        display_name: "GI".into(),
        category: SpawnFilter::Infantry,
        search_haystack: "e1x gi".into(),
    };
    let catalog = [other_unit];
    let mut edit = Edit::from_preset(&s.rows[0]);
    assert!(edit.unit_match(&catalog).is_none());
    *edit.field(Field::Unit) = "gi".into();
    assert_eq!(edit.unit_match(&catalog).unwrap().id, "E1X");
}

#[test]
fn viewer_gifts_defaults_follow_bases_and_the_last_ten_results_report_actual_counts() {
    let mut panel = CheatPanelState::new();
    panel.data.streamer = example();
    let s = &panel.data.streamer;
    for p in &s.rows {
        assert_eq!(s.order(p, 1).unwrap().waypoint, None);
    }
    let order = s.order(&s.rows[0], 1).unwrap();
    for _ in 0..11 {
        panel.report_gift(&order, Ok(3));
    }
    let s = &panel.data.streamer;
    assert_eq!(s.activity.len(), 10);
    assert!(s.activity[0].result.contains("3/5"));
    assert!(s.toast_until.is_some());
    let s = &mut panel.data.streamer;
    s.players.clear();
    let now = Instant::now();
    s.feed
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .gifts
        .push_back(Gift {
            name: "TikTok".into(),
            id: None,
            repeats: 1,
            received: now,
        });
    assert!(s.poll(now, false).1.is_none());
    assert!(!s.activity[0].success);
    assert_eq!(s.activity[0].gift, "TikTok");
}

#[test]
fn lost_feed_accounts_for_matching_inbox_and_pending_orders_without_delivering_after_disconnect() {
    let mut s = example();
    let now = Instant::now();
    let feed = s.feed.clone().unwrap();
    {
        let mut inbox = feed.lock().unwrap();
        inbox.connected = true;
        inbox.gifts.extend([rose(now), rose(now)]);
    }
    assert!(s.poll(now, false).1.is_some());
    assert_eq!(s.queued_units(), 5);
    {
        let mut inbox = feed.lock().unwrap();
        inbox.gifts.extend([
            rose(now),
            Gift {
                name: "Other".into(),
                id: None,
                ..rose(now)
            },
        ]);
        inbox.dropped = 2;
        inbox.closed = true;
    }
    assert!(s.poll(now + GAP, false).1.is_none());
    assert_eq!(s.dropped, 4);
    assert!(!s.running());
    assert!(s.connection_alert.is_some());
    assert_eq!(s.queued_units(), 0);
    assert!(s.poll(now + GAP + GAP, false).1.is_none());
}

#[test]
fn activity_uses_the_same_fixed_ai_seat_as_the_editor_after_an_elimination() {
    let mut panel = CheatPanelState::new();
    panel.data.streamer = example();
    let s = &panel.data.streamer;
    let mut p = s.rows[0].clone();
    p.player = 2;
    let order = s.order(&p, 1).unwrap();
    assert_eq!(order.target_house.as_deref(), Some("Other"));
    panel.report_gift(&order, Ok(5));
    let label = Streamer::seat_label(2);
    assert_ne!(label, Streamer::seat_label(1));
    assert!(panel.data.streamer.activity[0].result.starts_with(&label));
}

#[test]
fn fresh_gift_after_stall_is_admitted_before_stale_backlog_can_fill_the_queue() {
    let mut s = example();
    let now = Instant::now();
    s.next_spawn = Some(now + GAP);
    let feed = s.feed.clone().unwrap();
    feed.lock()
        .unwrap()
        .gifts
        .extend((0..LIMIT).map(|_| rose(now)));
    assert!(s.poll(now, false).1.is_none());
    assert_eq!(s.pending.len(), LIMIT);
    let later = now + MAX_DELAY + GAP;
    feed.lock().unwrap().gifts.extend([
        rose(now),
        Gift {
            repeats: 2,
            ..rose(later)
        },
    ]);
    let fresh = s.poll(later, false).1.unwrap();
    assert_eq!(fresh.count, 10);
    assert_eq!(s.dropped as usize, LIMIT + 1);
    assert!(s.pending.is_empty());
}
