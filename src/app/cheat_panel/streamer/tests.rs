use super::super::{HitTarget, PanelRect};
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
fn viewer_gifts_window_owns_all_gift_controls_and_leaves_the_wrench_independent() {
    let mut panel = CheatPanelState::new();
    panel.set_admitted(true);
    panel.allow_streamer(true);
    assert!(panel.take_dashboard_request());
    panel.allow_streamer(true);
    assert!(!panel.take_dashboard_request());
    let viewport = PanelRect::new(0., 0., 856., 736.);
    for strip in [Some(PanelRect::new(340., 736., 50., 32.)), None] {
        panel.set_console_strip(strip, viewport, 1.);
        let tools = panel.layout().dock.unwrap().tools;
        let (x, y) = (tools.x + tools.w * 0.5, tools.y + tools.h * 0.5);
        assert_eq!(panel.data.hit_test(x, y), Some(HitTarget::Tools));
        assert!(panel.pointer_button(x, y, MouseButton::Left, true).0);
        assert!(panel.pointer_button(x, y, MouseButton::Left, false).0);
        assert!(panel.is_open());
        assert!(panel.key_escape());
        panel.enable_cheats(false);
        panel.set_console_strip(strip, viewport, 1.);
        assert_eq!(panel.layout().dock.unwrap().tools, PanelRect::default());
        assert_eq!(panel.data.hit_test(x, y), None);
        assert!(!panel.pointer_button(x, y, MouseButton::Left, true).0);
        assert!(!panel.toggle_open());
        panel.set_open(true);
        assert!(!panel.is_open());
        panel.enable_cheats(true);
    }
    panel.enable_cheats(false);
    let mut clip = OsClipboard::default();
    let dir = tempfile::tempdir().unwrap();
    panel.prepare_streamer(
        Some(dir.path()),
        &mut clip,
        || vec!["Soviet".into()],
        |n| n <= 1,
    );
    for size in [(400, 476), (444, 528), (624, 640), (910, 1420)] {
        let ui = Layout::new(size);
        let click = |panel: &mut CheatPanelState, b| {
            let rect = ui.button(b);
            let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
            assert!(panel.data.hit_test(x, y).is_none());
            panel.dashboard_pointer(size, x, y);
            assert_eq!(
                panel.data.streamer.dashboard.hovered,
                Some(Target::Button(b))
            );
            panel.dashboard_click(true);
            panel.dashboard_click(false);
        };
        click(&mut panel, Button::Activity);
        let field = ui.field(Field::Gift);
        assert!(
            ui.hit(&panel.data.streamer, field.x + 3., field.y + 3.)
                .is_none()
        );
        click(&mut panel, Button::Presets);
        click(&mut panel, Button::New);
        assert!(!panel.is_typing());
        assert_eq!(panel.dashboard_ime_rect(size), Some(field));
        panel.dashboard_text("Rose");
        assert_eq!(panel.data.streamer.edit.gift, "Rose");
        let esc = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape);
        assert!(!panel.dashboard_key(&esc, None));
        assert!(panel.dashboard_key(&esc, None));
        assert!(!panel.is_open());
    }
}

#[test]
fn dashboard_focus_and_pause_do_not_drop_the_feed_or_leak_held_clicks() {
    let mut panel = CheatPanelState::new();
    panel.set_admitted(true);
    panel.data.streamer = example();
    panel.data.streamer.connected = true;
    let size = (488, 550);
    let pause = Layout::new(size).button(Button::Pause);
    panel.dashboard_opened();
    assert!(panel.needs_gift_editor());
    panel.dashboard_pointer(size, pause.x + 4., pause.y + 4.);
    panel.dashboard_click(true);
    panel.dashboard_blur();
    panel.dashboard_click(false);
    assert!(!panel.data.streamer.paused);
    assert!(panel.data.streamer.running());
    panel.dashboard_closed();
    assert!(!panel.needs_gift_editor());
    assert!(panel.data.streamer.running());
    panel.request_dashboard();
    assert!(panel.take_dashboard_request());
    panel.toggle_gifts_paused();
    assert!(panel.data.streamer.paused);
    panel.toggle_gifts_paused();
    assert!(!panel.data.streamer.paused);
    panel.reset_for_new_match();
    assert!(!panel.gifts_enabled() && !panel.data.streamer.running());
    panel.request_dashboard();
    assert!(!panel.take_dashboard_request());
}

#[test]
fn only_successful_live_gifts_can_change_the_battlefield_announcement() {
    let mut panel = CheatPanelState::new();
    panel.data.streamer = example();
    let stream = &panel.data.streamer;
    let mut spawn = stream.order(&stream.rows[0], 1).unwrap();
    spawn.test = true;
    panel.report_gift(&spawn, Ok(5));
    spawn.test = false;
    panel.report_gift(&spawn, Err("private details".into()));
    panel.report_gift(&spawn, Ok(0));
    assert!(panel.data.streamer.announcement.is_none());
    assert_eq!(panel.data.streamer.activity.len(), 3);
    panel.report_gift(&spawn, Ok(2));
    panel.report_gift(&spawn, Err("private details".into()));
    let published = panel.data.streamer.announcement.as_mut().unwrap();
    assert_eq!(published.gift, "Rose");
    assert!(published.result.starts_with(&tr("VERA:StreamHost")));
    assert!(published.result.contains("+2 E1"));
    assert!(!published.result.contains("private"));
    published.expires = Instant::now();
    panel.poll_streamer(false);
    assert!(panel.data.streamer.announcement.is_none());
    assert_eq!(panel.data.streamer.activity.len(), 5);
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
    assert!(s.announcement.is_some());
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
    assert_eq!(s.message, tr("VERA:StreamLost"));
    assert!(s.announcement.is_none());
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

#[test]
fn game_pause_redraws_an_empty_queue_without_a_new_feed_event() {
    let now = Instant::now();
    let mut stream = example();
    let feed = stream.feed.clone().unwrap();
    {
        let mut inbox = feed.lock().unwrap();
        inbox.connected = true;
        inbox.gifts.extend([rose(now), rose(now)]);
    }
    assert!(stream.poll(now, false).1.is_some());
    assert_eq!(stream.queued_units(), 5);
    let (changed, next) = stream.poll(now, true);
    assert!(changed && next.is_none());
    assert_eq!(stream.queued_units(), 0);
    assert!(!stream.poll(now, true).0);
    assert!(stream.poll(now + GAP, false).1.is_none());
}

#[test]
fn catalog_reused_only_for_the_current_scenario() {
    let mut panel = CheatPanelState::new();
    assert!(panel.needs_catalog(7));
    panel.install_catalog(Vec::new(), Vec::new(), 7);
    assert!(!panel.needs_catalog(7));
    assert!(panel.needs_catalog(8));
    panel.reset_for_new_match();
    assert!(panel.needs_catalog(7));
}
