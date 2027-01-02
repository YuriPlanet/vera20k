use super::feed::{Event, Feed, Gift};
use super::*;

fn example() -> Streamer {
    Streamer {
        available: true,
        initialized: true,
        mode: Mode::Custom,
        live: true,
        rows: presets::starter_set(),
        players: vec!["Soviet".into(), "Other".into()],
        waypoints: vec![None, Some(0), Some(1)],
        feed: Some({
            let feed = Feed::default();
            feed.lock().unwrap().connected = true;
            feed
        }),
        ..Default::default()
    }
}

fn rose(now: Instant) -> Event {
    Event::Gift(rose_gift(now), None)
}

fn rose_gift(now: Instant) -> Gift {
    Gift {
        name: "Rose".into(),
        id: Some(5655),
        coins: Some(1),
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
        likes: None,
        effect: Effect::Units,
        unit: "HTNK".into(),
        count: 3,
        player: 1,
        waypoint: Some(1),
    });
    let feed = stream.feed.clone().unwrap();
    {
        let mut inbox = feed.lock().unwrap();
        inbox.connected = true;
        inbox.events.push_back(Event::Gift(
            Gift {
                repeats: u16::MAX,
                ..rose_gift(now)
            },
            None,
        ));
        inbox.events.extend((0..LIMIT + 1).map(|_| rose(now)));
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
    feed.lock().unwrap().events.push_back(rose(now));
    stream.set_paused(true);
    stream.set_paused(false);
    assert!(stream.poll(now, false).1.is_none());
    feed.lock().unwrap().events.push_back(rose(now));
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
fn viewer_gifts_restore_the_selected_mode_and_keep_custom_rules_separate() {
    use crate::app::persistence::options_profile::RetailOptionsProfile;

    let dir = tempfile::tempdir().unwrap();
    let ini = dir.path().join("VERA.INI");
    let gifts = dir.path().join("StreamerGifts.json");
    std::fs::write(&ini, "[VERA]\nViewerGifts=no\n[Other]\nKeep=1\n").unwrap();
    let reload = || RetailOptionsProfile::from_ini_text(&std::fs::read_to_string(&ini).unwrap());
    let open = |panel: &mut CheatPanelState, profile: &RetailOptionsProfile| {
        panel.open_gifts_for_match();
        panel.set_admitted(true);
        panel.allow_streamer(true);
        panel.prepare_streamer(
            Some(dir.path()),
            profile.viewer_gifts_mode(),
            &mut OsClipboard::default(),
            || vec!["Opponent".into()],
            |_| true,
        );
        let stream = &panel.data.streamer;
        assert!(!stream.live && !stream.connected && stream.feed.is_none());
        assert!(stream.mode_to_save.is_none());
    };
    let mut panel = CheatPanelState::new();
    let mut profile = reload();
    open(&mut panel, &profile);
    assert_eq!(panel.data.streamer.mode, Mode::Reinforcements);
    assert!(!gifts.exists());
    let mut rule = panel.data.streamer.rows[0].clone();
    rule.count = 7;
    panel.data.streamer.store(Some(rule.clone())).unwrap();
    panel.persist_gift_mode(&mut profile, Some(dir.path()));
    assert_eq!(reload().viewer_gifts_mode(), Some(Mode::Custom));
    let saved_rules = std::fs::read(&gifts).unwrap();

    // A new match uses the retained profile. A full restart reads it from disk.
    panel.reset_for_new_match();
    assert!(!panel.gifts_for_match() && !panel.take_dashboard_request());
    open(&mut panel, &profile);
    assert_eq!(panel.data.streamer.active_rows()[0], rule);
    for mode in [
        Mode::Audience,
        Mode::Chaos,
        Mode::Reinforcements,
        Mode::Custom,
    ] {
        press(&mut panel, Button::Menu(Menu::Modes));
        press(&mut panel, Button::Mode(mode));
        panel.persist_gift_mode(&mut profile, Some(dir.path()));
        assert_eq!(profile.viewer_gifts_mode(), Some(mode));
        profile.commit_settings(dir.path()).unwrap();
        profile = reload();
        assert!(!profile.viewer_gifts() && !profile.skirmish_cheats());
        assert_eq!(profile.viewer_gifts_mode(), Some(mode));
        panel = CheatPanelState::new();
        open(&mut panel, &profile);
        assert_eq!(panel.data.streamer.mode, mode);
        assert_eq!(panel.data.streamer.rows[0], rule);
        assert_eq!(std::fs::read(&gifts).unwrap(), saved_rules);
    }
    assert!(std::fs::read_to_string(&ini).unwrap().contains("Keep=1"));

    // Existing presets from before mode selection was remembered still win.
    for ini_text in ["", "[VERA]\nViewerGiftsMode=Unknown\n"] {
        let mut legacy = CheatPanelState::new();
        open(&mut legacy, &RetailOptionsProfile::from_ini_text(ini_text));
        assert_eq!(legacy.data.streamer.mode, Mode::Custom);
        assert_eq!(legacy.data.streamer.active_rows()[0], rule);
    }
}

#[test]
fn viewer_gifts_failed_mode_write_keeps_the_last_saved_choice_and_can_retry() {
    use crate::app::persistence::options_profile::RetailOptionsProfile;

    let dir = tempfile::tempdir().unwrap();
    let mut profile = RetailOptionsProfile::default();
    let mut panel = streamer_match();
    let invalid = dir.path().join("file");
    std::fs::write(&invalid, b"").unwrap();
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    panel.persist_gift_mode(&mut profile, Some(&invalid));
    assert_eq!(profile.viewer_gifts_mode(), None);
    assert_eq!(panel.data.streamer.mode, Mode::Chaos);
    assert_eq!(
        panel.data.streamer.dashboard_notice(),
        Some("VERA:StreamModeSaveFailed")
    );
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    panel.persist_gift_mode(&mut profile, Some(dir.path()));
    assert_eq!(profile.viewer_gifts_mode(), Some(Mode::Chaos));
    assert_eq!(panel.data.streamer.dashboard_notice(), None);
}

#[test]
fn viewer_gifts_shortcut_works_before_setup_and_ignores_other_chords_and_repeats() {
    use winit::keyboard::{KeyCode, ModifiersState as Mods, PhysicalKey};

    let mut panel = CheatPanelState::new();
    let open = PhysicalKey::Code(KeyCode::KeyV);
    let pause = PhysicalKey::Code(KeyCode::KeyP);
    let both = Mods::CONTROL | Mods::ALT;
    for mods in [
        Mods::empty(),
        Mods::CONTROL,
        Mods::ALT,
        both | Mods::SHIFT,
        both | Mods::SUPER,
    ] {
        assert!(!panel.dashboard_shortcut(mods, open, false));
    }
    assert!(!panel.dashboard_shortcut(both, pause, false));
    assert!(panel.dashboard_shortcut(both, open, true));
    assert!(!panel.gifts_for_match());
    assert!(panel.dashboard_shortcut(both, open, false));
    assert!(panel.gifts_for_match() && !panel.gifts_enabled());
    panel.set_admitted(true);
    panel.allow_streamer(true);
    assert!(panel.take_dashboard_request());
    assert!(panel.dashboard_shortcut(both, open, true));
    assert!(!panel.take_dashboard_request());
    assert!(panel.dashboard_shortcut(both, open, false));
    assert!(panel.take_dashboard_request());
}

#[test]
fn viewer_gifts_window_owns_all_gift_controls_and_leaves_cheats_independent() {
    let mut panel = CheatPanelState::new();
    panel.set_admitted(true);
    panel.allow_streamer(true);
    assert!(panel.take_dashboard_request());
    panel.allow_streamer(true);
    assert!(!panel.take_dashboard_request());
    assert!(panel.toggle_open());
    assert!(panel.is_open());
    panel.enable_cheats(false);
    assert!(!panel.is_open());
    assert!(!panel.toggle_open());
    panel.set_open(true);
    assert!(!panel.is_open());
    let mut clip = OsClipboard::default();
    let dir = tempfile::tempdir().unwrap();
    panel.prepare_streamer(
        Some(dir.path()),
        None,
        &mut clip,
        || vec!["Soviet".into()],
        |n| n <= 1,
    );
    for size in [
        WindowProfile::Details.minimum(),
        WindowProfile::Details.size(),
        (555, 678),
        (624, 640),
        (888, 1084),
        (910, 1420),
    ] {
        let click = |panel: &mut CheatPanelState, b| {
            let rect = Layout::new(size, &panel.data.streamer).button(b);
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
        click(&mut panel, Button::Tab(Page::Activity));
        let ui = Layout::new(size, &panel.data.streamer);
        let field = ui.field(Field::Gift);
        assert!(
            ui.hit(&panel.data.streamer, field.x + 3., field.y + 3.)
                .is_none()
        );
        click(&mut panel, Button::Tab(Page::Editor));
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
    let pause = Layout::new(size, &panel.data.streamer).button(Button::Pause);
    panel.dashboard_opened();
    assert!(panel.needs_gift_editor());
    panel.dashboard_pointer(size, pause.x + 4., pause.y + 4.);
    panel.dashboard_click(true);
    panel.dashboard_blur();
    panel.dashboard_click(false);
    assert!(!panel.data.streamer.paused);
    assert!(panel.data.streamer.running());
    panel.dashboard_closed();
    assert!(
        panel.needs_gift_editor(),
        "the live guide still follows surviving players"
    );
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
    panel.set_admitted(true);
    panel.data.streamer = example();
    let stream = &panel.data.streamer;
    let mut spawn = stream.order(&stream.rows[0], 1).unwrap();
    spawn.test = true;
    panel.report_gift(&spawn, Ok(5));
    spawn.test = false;
    panel.report_gift(&spawn, Err("private details".into()));
    panel.report_gift(&spawn, Ok(0));
    assert!(panel.data.streamer.announcements.is_empty());
    assert_eq!(panel.data.streamer.activity.len(), 3);
    panel.report_gift(&spawn, Ok(2));
    panel.report_gift(&spawn, Err("private details".into()));
    let published = panel.data.streamer.announcements.last_mut().unwrap();
    assert_eq!(published.gift, "Rose");
    assert!(published.result.starts_with(&tr("VERA:StreamHost")));
    assert!(published.result.contains("+2 E1"));
    assert!(!published.result.contains("private"));
    published.expires = Instant::now();
    panel.poll_streamer(false, 0, 0);
    assert!(panel.data.streamer.announcements.is_empty());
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
    assert_eq!(s.announcements.len(), 1);
    let s = &mut panel.data.streamer;
    s.players.clear();
    let now = Instant::now();
    s.feed
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .events
        .push_back(Event::Gift(
            Gift {
                name: "TikTok".into(),
                id: None,
                coins: None,
                repeats: 1,
                received: now,
            },
            None,
        ));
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
        inbox.events.extend([rose(now), rose(now)]);
    }
    assert!(s.poll(now, false).1.is_some());
    assert_eq!(s.queued(), 1);
    {
        let mut inbox = feed.lock().unwrap();
        inbox.events.extend([
            rose(now),
            Event::Gift(
                Gift {
                    name: "Other".into(),
                    id: None,
                    ..rose_gift(now)
                },
                None,
            ),
        ]);
        inbox.dropped = 2;
        inbox.closed = true;
    }
    assert!(s.poll(now + GAP, false).1.is_none());
    assert_eq!(s.dropped, 4);
    assert!(!s.running());
    assert_eq!(s.message, tr("VERA:StreamLost"));
    assert!(s.announcements.is_empty());
    assert_eq!(s.queued(), 0);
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
    assert_eq!(
        panel.data.streamer.activity[0].recipient.as_ref(),
        Some(&label)
    );
    assert!(panel.data.streamer.message.contains(&label));
}

#[test]
fn fresh_gift_after_stall_is_admitted_before_stale_backlog_can_fill_the_queue() {
    let mut s = example();
    let now = Instant::now();
    s.next_spawn = Some(now + GAP);
    let feed = s.feed.clone().unwrap();
    feed.lock()
        .unwrap()
        .events
        .extend((0..LIMIT).map(|_| rose(now)));
    assert!(s.poll(now, false).1.is_none());
    assert_eq!(s.pending.len(), LIMIT);
    let later = now + MAX_DELAY + GAP;
    feed.lock().unwrap().events.extend([
        rose(now),
        Event::Gift(
            Gift {
                repeats: 2,
                ..rose_gift(later)
            },
            None,
        ),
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
        inbox.events.extend([rose(now), rose(now)]);
    }
    assert!(stream.poll(now, false).1.is_some());
    assert_eq!(stream.queued(), 1);
    let (changed, next) = stream.poll(now, true);
    assert!(changed && next.is_none());
    assert_eq!(stream.queued(), 0);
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

fn acknowledge_start(panel: &mut CheatPanelState) {
    {
        let mut inbox = panel.data.streamer.feed.as_ref().unwrap().lock().unwrap();
        inbox.drained = inbox.epoch;
    }
    panel.poll_streamer(false, 0, 0);
}

fn streamer_match() -> CheatPanelState {
    let mut panel = CheatPanelState::new();
    panel.set_admitted(true);
    let mut stream = example();
    stream.players.truncate(1);
    stream.select(Some(0));
    stream.live = false;
    stream.connected = true;
    stream.feed.as_ref().unwrap().lock().unwrap().connected = true;
    stream.select_mode(Mode::Reinforcements);
    panel.data.streamer = stream;
    for (i, name) in ["Local", "Soviet"].into_iter().enumerate() {
        panel.data.snapshot.houses.push(SpawnHouseEntry {
            house_key: name.to_owned(),
            display_name: "Not public".into(),
            color_rgb: [i as u8, 0, 0],
            is_local: i == 0,
        });
    }
    for id in ["E1", "E2", "HTNK", "APOC", "ZEP"] {
        panel.data.catalog.push(SpawnCatalogEntry {
            id: id.into(),
            display_name: format!("{id} unit"),
            category: SpawnFilter::Infantry,
            search_haystack: id.to_lowercase(),
        });
    }
    panel.set_audience_match(true, |_| true);
    panel.refresh_gift_guide();
    panel
}

#[test]
fn viewer_gifts_detection_does_not_start_interactions_and_lost_links_disarm() {
    let mut panel = streamer_match();
    let now = Instant::now();
    let feed = panel.data.streamer.feed.clone().unwrap();
    feed.lock().unwrap().events.push_back(rose(now));
    panel.poll_streamer(false, 0, 0);
    assert!(feed.lock().unwrap().paused);
    assert!(!panel.has_pending_actions());
    assert!(!panel.data.streamer.live);
    panel.data.stream_button(Button::Start);
    assert!(panel.data.streamer.live);
    assert!(!panel.data.streamer.active() && !panel.data.streamer.guide_visible());
    assert!(!feed.lock().unwrap().paused);
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active() && panel.data.streamer.guide_visible());
    panel.data.stream_button(Button::Pause);
    panel.data.stream_button(Button::Resume);
    assert!(!panel.data.streamer.active());
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active());
    assert!(!panel.has_pending_actions());
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    assert_eq!(panel.data.streamer.mode, Mode::Reinforcements);
    assert!(panel.data.streamer.mode_to_save.is_none());
    feed.lock().unwrap().events.push_back(rose(now));
    panel.poll_streamer(false, 0, 0);
    assert!(
        matches!(&panel.take_pending_actions()[..], [CheatPanelAction::StreamSpawn(s)] if s.count == 2)
    );
    feed.lock().unwrap().closed = true;
    panel.poll_streamer(false, 0, 0);
    assert!(!panel.data.streamer.live);
    panel.data.streamer.feed = Some(Feed::default());
    let mut fresh = panel.data.streamer.feed.as_ref().unwrap().lock().unwrap();
    fresh.connected = true;
    fresh.events.push_back(rose(now));
    drop(fresh);
    panel.poll_streamer(false, 0, 0);
    assert!(!panel.has_pending_actions() && !panel.data.streamer.live);
}

#[test]
fn viewer_gifts_opened_from_pause_need_resume_and_a_separate_start() {
    let mut panel = streamer_match();
    let feed = panel.data.streamer.feed.clone().unwrap();
    panel.open_gifts_for_match();
    panel.poll_streamer(true, 0, 0);
    assert_eq!(
        panel.data.streamer.dashboard_notice(),
        Some("VERA:StreamResumeToStart")
    );
    assert_eq!(dashboard_target(&panel, Button::Start), None);
    feed.lock().unwrap().events.push_back(rose(Instant::now()));
    panel.poll_streamer(false, 0, 0);
    assert!(!panel.data.streamer.live && !panel.has_pending_actions());
    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active() && !panel.has_pending_actions());
    panel.poll_streamer(true, 1, 0);
    feed.lock().unwrap().events.push_back(rose(Instant::now()));
    panel.poll_streamer(false, 1, 0);
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active() && !panel.has_pending_actions());
    feed.lock().unwrap().events.push_back(rose(Instant::now()));
    panel.poll_streamer(false, 2, 0);
    assert!(matches!(
        &panel.take_pending_actions()[..],
        [CheatPanelAction::StreamSpawn(_)]
    ));
}

#[test]
fn viewer_gifts_guides_match_the_active_rows_without_overwriting_custom_rules() {
    let mut panel = streamer_match();
    let custom = panel.data.streamer.rows.clone();
    for mode in Mode::ALL {
        panel.data.stream_button(Button::Mode(mode));
        panel.refresh_gift_guide();
        let stream = &panel.data.streamer;
        let guide = stream.guide_text();
        assert!(!guide.contains("Not public") && !guide.contains("Soviet"));
        for p in stream.active_rows() {
            assert!(p.valid());
            assert!(guide.contains(&p.gift));
            assert!(guide.contains(&p.result_label(&panel.data.catalog)));
            assert_eq!(Preset::from_code(&p.code().unwrap()), Some(p.clone()));
        }
        assert_eq!(stream.rows, custom);
    }
    panel.data.stream_button(Button::Preview);
    let s = &mut panel.data.streamer;
    assert!(s.guide_visible() && !s.live);
    let now = Instant::now();
    s.guide.tick(now, false);
    s.guide.tick(now + Duration::from_secs(6), false);
    assert_eq!(s.guide.index, 1);
    for (index, seconds) in [(2, 9), (3, 12)] {
        s.guide.tick(now + Duration::from_secs(seconds), false);
        assert_eq!(s.guide.index, index);
        assert!(s.guide_visible());
    }
    s.guide.tick(now + Duration::from_secs(15), false);
    assert!(!s.guide_visible());
    assert!(!panel.has_pending_actions());
    panel.data.snapshot.houses.pop();
    panel.data.streamer.guide_dirty = true;
    panel.refresh_gift_guide();
    assert_eq!(panel.data.streamer.guide.lines.len(), 2);
}

#[test]
fn viewer_gifts_custom_rewards_are_bounded_and_strikes_cool_down_after_success_only() {
    let mut panel = streamer_match();
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    panel.refresh_gift_guide();
    let stream = &panel.data.streamer;
    let totals: Vec<_> = stream
        .active_rows()
        .iter()
        .map(|p| stream.order(p, u16::MAX).unwrap().count)
        .collect();
    assert_eq!(totals, vec![5000, 4, 1, 1, 1]);
    let nuke = stream.order(&stream.pack[3], 1).unwrap();
    panel.report_gift(&nuke, Err("unavailable".into()));
    assert!(panel.data.streamer.cooldowns.is_empty());
    panel.report_gift(&nuke, Ok(1));
    panel.refresh_gift_guide();
    assert!(
        panel
            .data
            .streamer
            .guide_text()
            .contains(&tr("VERA:StreamRecharging"))
    );
    panel.data.stream_button(Button::Tab(Page::Editor));
    for effect in [
        Effect::Credits,
        Effect::IronCurtain,
        Effect::Nuke,
        Effect::Storm,
        Effect::Units,
    ] {
        panel.data.stream_button(Button::Effect(1));
        let s = &panel.data.streamer;
        assert_eq!(s.edit.effect, effect);
        assert_eq!(
            s.draft(&panel.data.catalog, &panel.data.snapshot.houses)
                .unwrap()
                .effect,
            effect
        );
        assert_eq!(s.edit.visible(Field::Unit), effect == Effect::Units);
        assert_eq!(
            s.edit.visible(Field::Count),
            matches!(effect, Effect::Units | Effect::Credits)
        );
    }
}

#[test]
fn viewer_gifts_audience_switching_cannot_repeat_free_units_or_redirect_earlier_orders() {
    let mut panel = streamer_match();
    panel.data.stream_button(Button::Mode(Mode::Audience));
    panel.refresh_gift_guide();
    panel.data.stream_button(Button::Start);
    acknowledge_start(&mut panel);
    let now = Instant::now();
    let stream = &mut panel.data.streamer;
    let join = |seat| Event::Team {
        seat,
        viewer: 42,
        received: now,
    };
    let feed = stream.feed.as_ref().unwrap();
    assert!(feed.lock().unwrap().audience);
    feed.lock().unwrap().events.extend([
        join(1),
        join(1),
        Event::Gift(rose_gift(now), Some(42)),
        join(0),
        Event::Gift(rose_gift(now), Some(42)),
        Event::Gift(rose_gift(now), Some(99)),
    ]);
    let first = stream.poll(now, false).1.unwrap();
    assert_eq!((first.player, first.count), (1, 1));
    assert_eq!(first.rival.as_deref(), Some("Soviet"));
    assert_eq!(first.target_house.as_deref(), Some("Soviet"));
    let queued: Vec<_> = stream
        .pending
        .iter()
        .map(|(_, s)| (s.player, s.count))
        .collect();
    assert_eq!(queued, vec![(1, 2), (0, 2), (1, 2)]);
    assert!(!stream.guide_text().contains("42"));
    stream.set_paused(true);
    assert!(stream.pending.is_empty());
    panel.audience_waves(100);
    assert!(!panel.has_pending_actions());
    assert!(panel.take_audience().is_none());
}

#[test]
fn viewer_gifts_returning_to_play_cannot_revive_a_superseded_audience_series() {
    let mut panel = streamer_match();
    panel.open_gifts_for_match();
    panel.data.stream_button(Button::Mode(Mode::Audience));
    panel.refresh_gift_guide();
    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    panel.freeze_audience();
    assert!(panel.ending_audience.is_some());
    panel.set_admitted(false);
    panel.set_admitted(true);
    panel.allow_streamer(true);
    assert!(panel.take_dashboard_request());
    assert!(!panel.data.streamer.live && panel.data.streamer.feed.is_none());
    assert!(panel.take_audience().is_none());
}

#[test]
fn viewer_gifts_only_the_same_live_duel_can_resume_and_queues_do_not_cross_rounds() {
    let mut panel = streamer_match();
    panel.open_gifts_for_match();
    panel.data.stream_button(Button::Mode(Mode::Audience));
    panel.set_audience_match(true, |_| false);
    panel.refresh_gift_guide();
    assert!(panel.data.streamer.guide_text().is_empty());
    assert!(!panel.data.streamer.visible(Button::CopyGuide));
    assert!(!panel.data.streamer.visible(Button::Preview));
    assert_eq!(
        panel.data.streamer.blocked_reason(),
        Some(tr("VERA:StreamTwoSides"))
    );
    panel.data.stream_button(Button::Start);
    assert!(!panel.data.streamer.live);
    panel.set_audience_match(true, |_| true);
    panel.refresh_gift_guide();
    panel.data.stream_button(Button::Start);
    acknowledge_start(&mut panel);
    let feed = panel.data.streamer.feed.clone().unwrap();
    let now = Instant::now();
    feed.lock().unwrap().events.push_back(Event::Team {
        viewer: 1,
        seat: 1,
        received: now,
    });
    panel.poll_streamer(false, 0, 0);
    panel.take_pending_actions();
    panel.audience_waves(1);
    panel.audience_waves(45);
    assert!(!panel.has_pending_actions());
    panel.audience_waves(46);
    panel.audience_waves(47);
    assert!(matches!(&panel.take_pending_actions()[..],
        [CheatPanelAction::StreamSpawn(a), CheatPanelAction::StreamSpawn(b)]
        if a.wave && b.wave && a.player == 0 && b.player == 1 && a.count == b.count
            && a.rival == b.rival && a.unit == b.unit));
    feed.lock().unwrap().events.push_back(rose(now));
    panel.freeze_audience();
    panel.set_admitted(false);
    assert!(panel.gifts_for_match());
    let mut series = panel.take_audience().unwrap();
    assert!(feed.lock().unwrap().paused && feed.lock().unwrap().events.is_empty());
    series.record_win(false);
    let mut next = streamer_match();
    next.open_gifts_for_match();
    next.resume_audience(series);
    assert!(next.gifts_for_match() && next.data.streamer.mode_to_save.is_none());
    assert!(next.data.streamer.live);
    assert_eq!(next.dashboard_profile(), WindowProfile::Compact);
    assert_eq!(next.data.streamer.recent, 0);
    assert_eq!(next.data.streamer.audience.round(), 2);
    assert_eq!(next.data.streamer.audience.wins, [0, 1]);
    assert_eq!(next.data.streamer.audience.seat(Some(1)), 1);
    assert!(next.data.streamer.pending.is_empty());
    assert!(!next.has_pending_actions());
    assert!(!feed.lock().unwrap().paused);
    feed.lock().unwrap().closed = true;
    assert!(next.take_audience().is_none());
}

#[test]
fn viewer_gifts_announce_strikes_through_impact_without_hiding_other_gifts() {
    let mut panel = streamer_match();
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    panel.refresh_gift_guide();
    panel.data.stream_button(Button::Start);
    acknowledge_start(&mut panel);
    panel.poll_streamer(false, 100, 250);
    for index in [3, 4, 0, 1] {
        let s = &panel.data.streamer;
        let spawn = s.order(&s.pack[index], 1).unwrap();
        panel.report_gift(&spawn, Ok(spawn.count));
    }
    let s = &mut panel.data.streamer;
    assert_eq!(s.announcements.len(), 3);
    for notice in &mut s.announcements {
        notice.expires = Instant::now();
    }
    panel.poll_streamer(false, 310, 250);
    assert_eq!(panel.data.streamer.announcements.len(), 2);
    panel.poll_streamer(false, 360, 250);
    assert_eq!(panel.data.streamer.announcements.len(), 1);
    assert_eq!(
        panel.data.streamer.announcements[0].strike,
        Some(Effect::Storm)
    );
    panel.poll_streamer(false, 410, 250);
    assert!(panel.data.streamer.announcements.is_empty());
}

#[test]
fn viewer_gifts_test_uses_the_full_custom_count_and_shares_live_cooldowns() {
    let mut panel = streamer_match();
    panel.data.stream_button(Button::Tab(Page::Editor));
    let editor = &mut panel.data.streamer.edit;
    editor.unit = "HTNK".into();
    editor.count = "20".into();
    let Some(CheatPanelAction::StreamSpawn(order)) = panel.data.stream_button(Button::Test) else {
        panic!("valid draft");
    };
    assert_eq!(order.count, 20);
    assert!(order.test);
    assert_eq!(panel.data.streamer.mode, Mode::Reinforcements);
    panel.data.streamer.edit.effect = Effect::Nuke;
    let Some(CheatPanelAction::StreamSpawn(nuke)) = panel.data.stream_button(Button::Test) else {
        panic!("valid strike");
    };
    assert!(nuke.test);
    panel.report_gift(&nuke, Ok(1));
    assert!(panel.data.streamer.announcements.is_empty());
    assert!(panel.gift_recharging(Effect::Nuke));
    assert!(panel.data.stream_button(Button::Test).is_none());
    assert_eq!(panel.data.streamer.message, tr("VERA:StreamRecharging"));
    assert!(!panel.gift_recharging(Effect::Storm));
}

#[test]
fn viewer_gifts_without_a_sender_prefer_the_smaller_team() {
    let mut teams = audience::Audience::default();
    assert!(teams.choose(12, 0));
    assert_eq!(teams.seat(None), 1);
    assert_eq!(teams.seat(None), 1);
    assert!(teams.choose(33, 1));
    assert_ne!(teams.seat(None), teams.seat(None));
    assert!(!teams.choose(12, 1));
    assert_eq!(teams.seat(None), 0);
}

#[test]
fn viewer_gifts_can_inspect_every_custom_page_and_cancel_the_preview() {
    let mut panel = streamer_match();
    let s = &mut panel.data.streamer;
    let rule = s.rows[0].clone();
    s.rows = (0..12)
        .map(|i| Preset {
            gift: format!("Gift {i}"),
            ..rule.clone()
        })
        .collect();
    s.select_mode(Mode::Custom);
    panel.refresh_gift_guide();
    assert!(panel.data.streamer.visible(Button::GuidePage(1)));
    panel.data.stream_button(Button::GuidePage(-1));
    panel.poll_streamer(false, 0, 0);
    assert_eq!(panel.data.streamer.guide.index, 10);
    panel.dashboard_scroll(1.);
    assert_eq!(panel.data.streamer.guide.index, 5);
    panel.data.stream_button(Button::Preview);
    assert!(!panel.data.streamer.visible(Button::GuidePage(1)));
    let start = Instant::now();
    for i in 0..12 {
        let s = &mut panel.data.streamer;
        s.guide.tick(start + Duration::from_secs(i * 3), true);
        assert!(s.guide_visible());
        assert_eq!(s.guide.current().unwrap().gift, format!("Gift {i}"));
    }
    let s = &mut panel.data.streamer;
    s.guide.tick(start + Duration::from_secs(36), true);
    assert!(!s.guide_visible());
    panel.data.stream_button(Button::Preview);
    panel.data.stream_button(Button::Preview);
    assert!(!panel.data.streamer.guide_visible());
    assert!(!panel.has_pending_actions());
}

#[test]
fn viewer_gifts_controls_match_the_visible_editor_at_each_size() {
    use winit::window::CursorIcon;
    for size in [
        WindowProfile::Details.minimum(),
        WindowProfile::Details.size(),
        (555, 678),
        (888, 1084),
        (640, 540),
        (910, 1420),
    ] {
        let mut panel = streamer_match();
        panel.data.stream_button(Button::Tab(Page::Editor));
        panel.dashboard_resized(size);
        let click = |panel: &mut CheatPanelState, button| {
            let ui = Layout::new(size, &panel.data.streamer);
            let r = ui.button(button);
            assert!(
                r.x >= 0. && r.y >= 0. && r.right() <= size.0 as f32 && r.bottom() <= size.1 as f32
            );
            panel.dashboard_pointer(size, r.x + r.w * 0.5, r.y + r.h * 0.5);
            assert_eq!(panel.dashboard_cursor(), CursorIcon::Pointer);
            assert_eq!(
                panel.data.streamer.dashboard.hovered,
                Some(Target::Button(button))
            );
            panel.dashboard_click(true);
            panel.dashboard_click(false);
        };
        click(&mut panel, Button::Row(0));
        let ui = Layout::new(size, &panel.data.streamer);
        let extra = panel.data.streamer.rows[0].clone();
        panel.data.streamer.rows.resize(ui.row_count, extra.clone());
        let last = Button::Row(ui.row_count - 1);
        let row = ui.button(last);
        let (x, y) = (row.right() - 3., row.y + row.h * 0.5);
        assert_eq!(
            ui.hit(&panel.data.streamer, x, y),
            Some(Target::Button(last))
        );
        panel.data.streamer.rows.push(extra);
        let ui = Layout::new(size, &panel.data.streamer);
        assert_eq!(
            ui.hit(&panel.data.streamer, x, y),
            Some(Target::Button(Button::Scroll(1)))
        );
        click(&mut panel, Button::Scroll(1));
        assert_eq!(panel.data.streamer.first, 1);
        click(&mut panel, Button::Row(ui.row_count));
        assert_eq!(panel.data.streamer.selected, Some(ui.row_count));
        for effect in [
            Effect::Units,
            Effect::Credits,
            Effect::IronCurtain,
            Effect::Nuke,
            Effect::Storm,
        ] {
            let stream = &panel.data.streamer;
            let ui = Layout::new(size, stream);
            assert_eq!(stream.edit.effect, effect);
            let gift = ui.field(Field::Gift);
            let neighbor = match effect {
                Effect::Units => ui.button(Button::Unit(-1)).x,
                Effect::Credits => ui.field(Field::Count).x,
                _ => ui.button(Button::Save).right(),
            };
            assert!(
                gift.right() <= neighbor + 0.01
                    && ((neighbor - gift.right()) / ui.column_scale) < 11.
            );
            let player = ui.button(Button::Player(1));
            assert_eq!(
                stream.visible(Button::Location(1)),
                effect != Effect::Credits
            );
            if effect == Effect::Credits {
                assert!((player.right() - ui.button(Button::Save).right()).abs() < 0.01);
            } else {
                assert!(player.right() < ui.button(Button::Location(-1)).x);
            }
            panel.dashboard_pointer(size, gift.right() - 2., gift.y + gift.h * 0.5);
            assert_eq!(panel.dashboard_cursor(), CursorIcon::Text);
            panel.dashboard_click(true);
            panel.dashboard_click(false);
            assert_eq!(panel.dashboard_ime_rect(size), Some(gift));
            click(&mut panel, Button::Effect(1));
            assert_eq!(panel.dashboard_ime_rect(size), None);
        }
        panel.dashboard_blur();
        assert_eq!(panel.dashboard_cursor(), CursorIcon::Default);
        panel.dashboard_resized(WindowProfile::Details.size());
        let stream = &panel.data.streamer;
        assert_eq!(stream.first + ROWS - 1, stream.selected.unwrap());
        assert_eq!(stream.editor_rows(), ROWS);
    }
}

fn dashboard_target(panel: &CheatPanelState, b: Button) -> Option<Target> {
    let stream = &panel.data.streamer;
    let ui = Layout::new(panel.dashboard_profile().size(), stream);
    let r = ui.button(b);
    ui.hit(stream, r.x + r.w / 2., r.y + r.h / 2.)
}

fn press(panel: &mut CheatPanelState, b: Button) {
    let before = panel.dashboard_profile();
    let size = before.size();
    let ui = Layout::new(size, &panel.data.streamer);
    let r = ui.button(b);
    assert!(
        r.x >= 0. && r.y >= 0. && r.right() <= size.0 as f32 && r.bottom() <= size.1 as f32,
        "{b:?} outside {size:?}"
    );
    panel.dashboard_pointer(size, r.x + r.w / 2., r.y + r.h / 2.);
    assert_eq!(
        panel.data.streamer.dashboard.hovered,
        Some(Target::Button(b))
    );
    panel.dashboard_click(true);
    panel.dashboard_click(false);
    panel.refresh_gift_guide();
    if before != panel.dashboard_profile() {
        panel.dashboard_resized(panel.dashboard_profile().size());
    }
}

#[test]
fn viewer_gifts_play_controls_follow_connection_and_live_status() {
    let mut panel = streamer_match();
    panel.data.streamer.connected = false;
    assert_eq!(panel.dashboard_profile(), WindowProfile::Setup);
    assert_eq!(dashboard_target(&panel, Button::Start), None);
    assert_eq!(
        dashboard_target(&panel, Button::Connect),
        Some(Target::Button(Button::Connect))
    );
    panel.poll_streamer(false, 0, 0);
    assert_eq!(panel.dashboard_profile(), WindowProfile::Setup);
    for button in [
        Button::Disconnect,
        Button::Menu(Menu::Modes),
        Button::Menu(Menu::Guide),
        Button::Start,
    ] {
        assert_eq!(
            dashboard_target(&panel, button),
            Some(Target::Button(button))
        );
    }
    for mode in Mode::ALL {
        assert_ne!(
            dashboard_target(&panel, Button::Mode(mode)),
            Some(Target::Button(Button::Mode(mode)))
        );
        press(&mut panel, Button::Menu(Menu::Modes));
        press(&mut panel, Button::Mode(mode));
        assert_eq!(panel.data.streamer.mode, mode);
        assert_eq!(panel.data.streamer.dashboard.menu, None);
    }
    press(&mut panel, Button::Menu(Menu::Guide));
    for button in [Button::Preview, Button::Guide, Button::CopyGuide] {
        assert_eq!(
            dashboard_target(&panel, button),
            Some(Target::Button(button))
        );
    }
    press(&mut panel, Button::Preview);
    assert!(panel.data.streamer.guide.preview);
    press(&mut panel, Button::Start);
    assert!(!panel.data.streamer.guide.preview);
    assert_eq!(panel.dashboard_profile(), WindowProfile::Compact);
    assert!(!panel.data.streamer.active());
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active());
    assert!(!panel.data.streamer.visible(Button::Start));
    assert!(!panel.data.streamer.visible(Button::Preview));
    assert!(!panel.data.streamer.visible(Button::Menu(Menu::Modes)));
    press(&mut panel, Button::Menu(Menu::Guide));
    press(&mut panel, Button::Pause);
    assert!(panel.data.streamer.paused);
    assert_eq!(panel.dashboard_profile(), WindowProfile::Compact);
    press(&mut panel, Button::Resume);
    acknowledge_start(&mut panel);
    assert!(panel.data.streamer.active());
    press(&mut panel, Button::Tab(Page::Activity));
    assert_eq!(panel.dashboard_profile(), WindowProfile::Details);
    assert_eq!(dashboard_target(&panel, Button::Guide), None);
    press(&mut panel, Button::Tab(Page::Play));
    assert_eq!(panel.dashboard_profile(), WindowProfile::Compact);
    press(&mut panel, Button::Menu(Menu::Help));
    press(&mut panel, Button::Stop);
    assert_eq!(panel.dashboard_profile(), WindowProfile::Setup);
    assert!(!panel.data.streamer.live);
}

#[test]
fn viewer_gifts_menus_close_without_clicking_through_or_closing_the_dashboard() {
    use winit::keyboard::{Key, NamedKey};
    let mut panel = streamer_match();
    let key = |panel: &mut CheatPanelState, k| assert!(!panel.dashboard_key(&Key::Named(k), None));
    press(&mut panel, Button::Menu(Menu::Modes));
    key(&mut panel, NamedKey::ArrowDown);
    key(&mut panel, NamedKey::Enter);
    assert_eq!(panel.data.streamer.mode, Mode::Audience);
    press(&mut panel, Button::Menu(Menu::Guide));
    key(&mut panel, NamedKey::ArrowDown);
    key(&mut panel, NamedKey::Enter);
    assert!(panel.data.streamer.guide.hidden);
    press(&mut panel, Button::Menu(Menu::Help));
    key(&mut panel, NamedKey::Escape);
    assert!(panel.data.streamer.dashboard.menu.is_none());
    press(&mut panel, Button::Menu(Menu::Help));
    assert_eq!(dashboard_target(&panel, Button::Disconnect), None);
    let size = WindowProfile::Setup.size();
    let r = Layout::new(size, &panel.data.streamer).button(Button::Start);
    panel.dashboard_pointer(size, r.x + 4., r.y + 4.);
    panel.dashboard_click(true);
    panel.dashboard_pointer(size, r.x + 4., r.y + 4.);
    panel.dashboard_click(false);
    assert!(panel.data.streamer.dashboard.menu.is_none());
    assert!(!panel.data.streamer.live);
    press(&mut panel, Button::Menu(Menu::Guide));
    panel.dashboard_blur();
    assert!(panel.data.streamer.dashboard.menu.is_none());
}

#[test]
fn viewer_gifts_live_rule_browsing_is_read_only_and_independent_of_the_broadcast() {
    let mut panel = streamer_match();
    let rule = panel.data.streamer.rows[0].clone();
    panel.data.streamer.rows = (0..12)
        .map(|i| Preset {
            gift: format!("Gift {i}"),
            ..rule.clone()
        })
        .collect();
    press(&mut panel, Button::Menu(Menu::Modes));
    press(&mut panel, Button::Mode(Mode::Custom));
    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    press(&mut panel, Button::Tab(Page::Editor));
    let draft = panel.data.streamer.edit.gift.clone();
    let guide = panel.data.streamer.guide.index;
    assert!(!panel.data.streamer.editing());
    press(&mut panel, Button::GuidePage(1));
    assert_eq!(panel.data.streamer.guide_page(), 1);
    panel.dashboard_scroll(-1.);
    assert_eq!(panel.data.streamer.guide_page(), 2);
    assert_eq!(panel.data.streamer.guide.index, guide);
    assert!(panel.data.streamer.guide_visible());
    for b in [
        Button::New,
        Button::Delete,
        Button::Test,
        Button::Save,
        Button::Effect(1),
    ] {
        assert_ne!(dashboard_target(&panel, b), Some(Target::Button(b)));
        assert!(panel.data.stream_button(b).is_none());
    }
    assert_eq!(panel.data.streamer.edit.gift, draft);
    assert_eq!(panel.data.streamer.rows.len(), 12);
    assert!(!panel.has_pending_actions());
    press(&mut panel, Button::Menu(Menu::Guide));
    press(&mut panel, Button::Guide);
    assert!(panel.data.streamer.guide.hidden);
    press(&mut panel, Button::Tab(Page::Play));
    press(&mut panel, Button::Menu(Menu::Guide));
    let feed = panel.data.streamer.feed.clone().unwrap();
    feed.lock().unwrap().closed = true;
    panel.poll_streamer(false, 0, 0);
    assert!(!panel.data.streamer.live);
    assert_eq!(panel.dashboard_profile(), WindowProfile::Setup);
    assert!(panel.data.streamer.dashboard.menu.is_none());
    assert_eq!(panel.data.streamer.message, tr("VERA:StreamLost"));
}

#[test]
fn viewer_gifts_compact_history_only_includes_this_session() {
    let mut panel = streamer_match();
    let s = &panel.data.streamer;
    let mut order = s.order(&s.rows[0], 1).unwrap();
    order.test = true;
    panel.report_gift(&order, Ok(order.count));
    assert_eq!(panel.data.streamer.recent, 0);
    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    assert_eq!(panel.data.streamer.recent, 0);
    order.test = false;
    for name in ["A", "B", "C", "D"] {
        order.gift = name.to_owned();
        panel.report_gift(&order, Ok(order.count));
    }
    let s = &panel.data.streamer;
    assert_eq!(s.recent, 3);
    assert_eq!(
        s.activity
            .iter()
            .take(s.recent)
            .map(|n| n.gift.as_str())
            .collect::<Vec<_>>(),
        ["D", "C", "B"]
    );
    assert_eq!(s.activity.len(), 5);
    press(&mut panel, Button::Stop);
    panel.data.stream_button(Button::Start);
    assert!(panel.data.streamer.live);
    assert_eq!(panel.data.streamer.recent, 0);
    assert_eq!(panel.data.streamer.activity.len(), 5);
}

#[test]
fn viewer_gifts_keep_action_feedback_visible_through_a_burst() {
    let mut panel = streamer_match();
    panel.data.stream_button(Button::Start);
    acknowledge_start(&mut panel);
    let feed = panel.data.streamer.feed.clone().unwrap();
    let now = Instant::now();
    feed.lock().unwrap().events.extend([rose(now), rose(now)]);
    panel.poll_streamer(false, 0, 0);
    assert_eq!(panel.data.streamer.queued(), 1);
    // A mode click already in flight when the stream starts cannot edit the pack.
    panel.data.stream_button(Button::Mode(Mode::Chaos));
    let stream = &mut panel.data.streamer;
    assert_eq!(stream.page, Page::Play);
    let (key, end) = stream.dashboard.feedback.unwrap();
    assert_eq!(key, "VERA:StreamStopFirst");
    stream.notice("Rose".into(), "Delivered".into(), true);
    assert_eq!(stream.dashboard.feedback, Some((key, end)));
    assert!(!stream.dashboard.expire_feedback(now));
    assert!(stream.dashboard.expire_feedback(end));
    assert!(stream.dashboard.feedback.is_none());
    stream.dashboard.show_feedback("VERA:StreamGuideCopied");
    panel.data.stream_button(Button::Stop);
    assert!(panel.data.streamer.dashboard.feedback.is_none());
}

#[test]
fn viewer_gifts_double_click_stop_stays_connected_in_standby() {
    for page in [Page::Editor, Page::Play, Page::Activity] {
        let mut panel = streamer_match();
        press(&mut panel, Button::Start);
        acknowledge_start(&mut panel);
        press(&mut panel, Button::Tab(page));
        // A maximized window keeps the same dimensions on every page.
        let size = if page == Page::Editor {
            WindowProfile::Setup.size()
        } else {
            (800, 900)
        };
        let rect = Layout::new(size, &panel.data.streamer).button(Button::Stop);
        let (x, y) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        let click = |panel: &mut CheatPanelState, down, up| {
            panel.dashboard_pointer(size, x, y);
            panel.dashboard_click_at(true, down);
            panel.dashboard_pointer(size, x, y);
            panel.dashboard_click_at(false, up);
        };
        click(&mut panel, now, now);
        assert_eq!(panel.dashboard_profile(), WindowProfile::Setup);
        panel.dashboard_resized(size);
        panel.dashboard_pointer(size, x, y);
        let next = if page == Page::Activity {
            Button::Disconnect
        } else {
            Button::Start
        };
        assert_eq!(
            panel.data.streamer.dashboard.hovered,
            Some(Target::Button(next))
        );
        // A quick second click and a slower desktop double-click must both
        // leave the stream disarmed, even if the mouse is held past the guard.
        let quick = now + Duration::from_millis(180);
        click(&mut panel, quick, quick);
        assert!(!panel.data.streamer.live && panel.data.streamer.connected);
        click(&mut panel, now + Duration::from_millis(500), later);
        assert!(!panel.data.streamer.live && panel.data.streamer.connected);
        click(&mut panel, later, later);
        assert_eq!(panel.data.streamer.live, next == Button::Start);
        assert_eq!(panel.data.streamer.connected, next != Button::Disconnect);
    }
}

#[test]
fn viewer_gifts_copy_response_temporarily_replaces_pause_hint() {
    for live in [false, true] {
        let mut panel = streamer_match();
        if live {
            press(&mut panel, Button::Start);
            acknowledge_start(&mut panel);
        }
        panel.poll_streamer(true, 0, 0);
        for key in ["VERA:StreamGuideCopied", "VERA:StreamCopyError"] {
            press(&mut panel, Button::Menu(Menu::Guide));
            press(&mut panel, Button::CopyGuide);
            let stream = &mut panel.data.streamer;
            assert_eq!(stream.clipboard.take(), Some(Button::CopyGuide));
            stream.dashboard.show_feedback(key);
            assert!(!stream.active());
            assert_eq!(stream.dashboard_notice(), Some(key));
            let (_, end) = stream.dashboard.feedback.unwrap();
            assert!(stream.dashboard.expire_feedback(end));
            let hint = if live {
                "VERA:StreamGamePaused"
            } else {
                "VERA:StreamResumeToStart"
            };
            assert_eq!(stream.dashboard_notice(), Some(hint));
        }
    }
}

fn likes_match(every: u32, cooldown: u16) -> Streamer {
    let mut stream = example();
    let mut rule = stream.rows[0].clone();
    rule.gift.clear();
    rule.likes = Some(likes::LikeRule { every, cooldown });
    rule.unit = "HTNK".into();
    rule.count = 1;
    stream.rows.push(rule);
    stream
}

fn send_likes(s: &Streamer, count: u32, received: Instant) {
    s.feed
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .events
        .push_back(Event::Likes { count, received });
}

#[test]
fn viewer_likes_share_progress_with_a_bounded_cooldown_and_preserve_the_remainder() {
    let mut s = likes_match(100, 5);
    let now = Instant::now();
    send_likes(&s, 35, now);
    assert!(s.poll(now, false).1.is_none());
    assert!(s.like_progress().unwrap().contains("35/100"));
    send_likes(&s, 190, now);
    let tank = s.poll(now, false).1.unwrap();
    assert_eq!(
        (tank.unit.as_str(), tank.count, tank.test),
        ("HTNK", 1, false)
    );
    assert!(s.like_waiting());
    assert_eq!(s.dropped, 0);
    send_likes(&s, 300, now);
    assert!(s.poll(now + GAP, false).1.is_none());
    assert_eq!(s.dropped, 3);
    assert!(s.poll(now + Duration::from_millis(4999), false).1.is_none());
    assert_eq!(
        s.poll(now + Duration::from_secs(5), false).1.unwrap().unit,
        "HTNK"
    );
    assert!(s.like_progress().unwrap().contains("25/100"));
    assert!(s.poll(now + Duration::from_secs(10), false).1.is_none());
    send_likes(&s, 75, now + Duration::from_secs(10));
    assert!(s.poll(now + Duration::from_secs(10), false).1.is_some());
}

#[test]
fn viewer_likes_yield_to_gifts_respect_effect_limits_and_cancel_on_pause_and_stop() {
    let now = Instant::now();
    let mut s = likes_match(50, 1);
    let feed = s.feed.clone().unwrap();
    send_likes(&s, 50, now);
    feed.lock().unwrap().events.push_back(rose(now));
    let gift = s.poll(now, false).1.unwrap();
    assert_eq!(gift.unit, "E1");
    assert!(s.like_waiting());
    assert!(
        s.poll(now + GAP - Duration::from_millis(1), false)
            .1
            .is_none()
    );
    assert_eq!(s.poll(now + GAP, false).1.unwrap().unit, "HTNK");
    send_likes(&s, 50, now);
    assert!(s.poll(now + GAP, false).1.is_none());
    assert!(s.like_waiting());
    s.set_paused(true);
    assert!(!s.like_waiting());
    s.set_paused(false);
    {
        let mut inbox = feed.lock().unwrap();
        inbox.drained = inbox.epoch;
    }
    let later = now + Duration::from_secs(2);
    assert!(s.poll(later, false).1.is_none());
    let rule = s.rows.last_mut().unwrap();
    rule.effect = Effect::Storm;
    rule.unit.clear();
    s.cooldowns.push((Effect::Storm, later + GAP));
    send_likes(&s, 50, later);
    assert!(s.poll(later, false).1.is_none());
    assert_eq!(s.poll(later + GAP, false).1.unwrap().effect, Effect::Storm);
    send_likes(&s, 55, later + GAP);
    s.poll(later + GAP, false);
    assert!(s.like_waiting());
    s.stop();
    assert!(!s.like_waiting());
    assert!(s.like_progress().unwrap().contains("0/50"));
}

#[test]
fn viewer_likes_ignore_stale_batches_other_modes_and_disconnected_or_paused_feeds() {
    let mut s = likes_match(100, 1);
    let now = Instant::now();
    send_likes(&s, 100, now);
    let later = now + MAX_DELAY + GAP;
    assert!(s.poll(later, false).1.is_none());
    for mode in [Mode::Reinforcements, Mode::Chaos, Mode::Audience] {
        s.select_mode(mode);
        send_likes(&s, 100, later);
        assert!(s.poll(later, false).1.is_none());
        assert!(s.like_progress().is_none());
    }
    s.select_mode(Mode::Custom);
    send_likes(&s, 100, later);
    assert!(s.poll(later, true).1.is_none());
    assert!(s.like_progress().unwrap().contains("0/100"));
    let feed = s.feed.clone().unwrap();
    s.poll(later, false);
    {
        let mut inbox = feed.lock().unwrap();
        inbox.drained = inbox.epoch;
    }
    send_likes(&s, 200, later);
    assert!(s.poll(later, false).1.is_some());
    assert!(s.like_waiting());
    feed.lock().unwrap().closed = true;
    assert!(s.poll(later + Duration::from_secs(2), false).1.is_none());
    assert!(!s.live && !s.like_waiting());
}

#[test]
fn viewer_tap_preset_is_optional_validated_shareable_and_independent_of_old_gifts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("StreamerGifts.json");
    let mut panel = streamer_match();
    panel.data.streamer.path = Some(path.clone());
    let original = panel.data.streamer.rows.clone();
    presets::save(&path, &original).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("likes"));
    assert_eq!(presets::load(&path).unwrap(), original);
    press(&mut panel, Button::Tab(Page::Editor));
    press(&mut panel, Button::Likes);
    assert!(panel.data.streamer.selected.is_none());
    assert_eq!(panel.data.streamer.edit.threshold, "100");
    assert_eq!(panel.data.streamer.edit.cooldown, "5");
    for (threshold, delay) in [("0", "5"), ("1000000", "1"), ("1", "0"), ("1", "301")] {
        panel.data.streamer.edit.threshold = threshold.into();
        panel.data.streamer.edit.cooldown = delay.into();
        press(&mut panel, Button::Save);
        assert_eq!(panel.data.streamer.message, tr("VERA:StreamBadLikes"));
        assert_eq!(presets::load(&path).unwrap(), original);
    }
    panel.data.streamer.edit.threshold = "80".into();
    panel.data.streamer.edit.cooldown = "4".into();
    press(&mut panel, Button::Save);
    let saved = presets::load(&path).unwrap();
    assert_eq!(saved.len(), original.len() + 1);
    assert_eq!(saved[..original.len()], original);
    let last = saved.last().unwrap();
    assert_eq!(
        last.likes,
        Some(likes::LikeRule {
            every: 80,
            cooldown: 4
        })
    );
    assert!(
        panel
            .data
            .streamer
            .guide_text()
            .contains(&last.likes.unwrap().label())
    );
    let code = last.code().unwrap();
    assert_eq!(Preset::from_code(&code).as_ref(), Some(last));
    assert!(Preset::from_code(&code.replace("\"every\":80", "\"every\":0")).is_none());
    assert!(Preset::from_code(&code.replace("\"gift\":\"\"", "\"gift\":\"Rose\"")).is_none());
    let mut duplicate = saved.clone();
    duplicate.push(last.clone());
    presets::save(&path, &duplicate).unwrap();
    assert!(presets::load(&path).is_err());
    press(&mut panel, Button::Row(1));
    press(&mut panel, Button::Likes);
    assert_eq!(panel.data.streamer.selected, Some(original.len()));
    assert_eq!(panel.data.streamer.edit.threshold, "80");
    assert_eq!(panel.data.streamer.edit.cooldown, "4");
    assert!(!panel.has_pending_actions());
}

#[test]
fn gift_picker_search_keyboard_and_mouse_respect_the_underlying_draft() {
    use winit::keyboard::{Key, NamedKey};
    let mut panel = streamer_match();
    press(&mut panel, Button::Tab(Page::Editor));
    let untouched = panel.data.streamer.rows.clone();
    press(&mut panel, Button::Browse(Source::Catalog));
    assert_ne!(
        dashboard_target(&panel, Button::Test),
        Some(Target::Button(Button::Test))
    );
    let picker = |p: &CheatPanelState| {
        p.data
            .streamer
            .dashboard
            .picker
            .as_ref()
            .unwrap()
            .visible()
            .map(|g| g.description())
            .collect::<Vec<_>>()
    };
    assert!(picker(&panel)[0].contains("Rose"));
    press(&mut panel, Button::Turn(1));
    assert!(!picker(&panel)[0].contains("Rose"));
    panel.dashboard_text("dOuGh");
    assert_eq!(picker(&panel).len(), 1);
    assert!(picker(&panel)[0].contains("#5879"));
    press(&mut panel, Button::ClearSearch);
    panel.dashboard_text("#5655");
    assert_eq!(picker(&panel).len(), 1);
    press(&mut panel, Button::Pick(0));
    assert_eq!(panel.data.streamer.selected, Some(0));
    assert_eq!(panel.data.streamer.edit.gift, "#5655");
    assert_eq!(panel.data.streamer.edit.count, "5");
    press(&mut panel, Button::Browse(Source::Catalog));
    panel.dashboard_text("no such gift");
    assert!(picker(&panel).is_empty());
    panel.dashboard_key(&Key::Named(NamedKey::Enter), None);
    assert!(!panel.dashboard_key(&Key::Named(NamedKey::Escape), None));
    assert!(panel.data.streamer.dashboard.picker.is_none());
    assert_eq!(panel.data.streamer.edit.gift, "#5655");
    press(&mut panel, Button::Browse(Source::Catalog));
    panel.dashboard_text("5879");
    panel.dashboard_key(&Key::Named(NamedKey::ArrowDown), None);
    panel.dashboard_key(&Key::Named(NamedKey::Enter), None);
    let s = &panel.data.streamer;
    assert!(s.selected.is_none());
    assert_eq!(s.edit.gift, "#5879");
    assert_eq!(s.rows, untouched);
    assert!(!panel.has_pending_actions());
}

#[test]
fn recent_gifts_keep_unmapped_ids_and_live_prices_and_open_safe_drafts() {
    let mut panel = streamer_match();
    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    let s = &mut panel.data.streamer;
    let now = Instant::now();
    for id in 70000..70040 {
        s.remember_gift(&Gift {
            name: format!("Gift {id}"),
            id: Some(id),
            ..rose_gift(now)
        });
    }
    assert_eq!(s.recent_gifts.len(), 30);
    assert_eq!(s.recent_gifts.back().unwrap().id, Some(70010));
    let feed = s.feed.clone().unwrap();
    for (name, id, coins) in [
        ("Doughnut", Some(5879), Some(31)),
        ("Other", None, None),
        ("", Some(5879), None),
    ] {
        let gift = Gift {
            name: name.into(),
            id,
            coins,
            ..rose_gift(now)
        };
        feed.lock()
            .unwrap()
            .events
            .push_back(Event::Gift(gift, None));
    }
    assert!(s.poll(now, false).1.is_none());
    assert_eq!(s.recent_gifts[0].name, "Doughnut");
    assert_eq!(s.recent_gifts[0].coins, Some(31));
    assert_eq!(s.recent_gifts[1].name, "Other");
    assert_eq!(
        s.recent_gifts.iter().filter(|c| c.id == Some(5879)).count(),
        1
    );
    press(&mut panel, Button::Tab(Page::Editor));
    for b in [
        Button::Browse(Source::Catalog),
        Button::Browse(Source::Recent),
        Button::Likes,
    ] {
        assert_ne!(dashboard_target(&panel, b), Some(Target::Button(b)));
        panel.data.stream_button(b);
    }
    assert!(panel.data.streamer.dashboard.picker.is_none());
    press(&mut panel, Button::Stop);
    press(&mut panel, Button::Tab(Page::Editor));
    press(&mut panel, Button::UseLast);
    assert_eq!(panel.data.streamer.edit.gift, "#5879");
    assert!(panel.data.streamer.selected.is_none());
    press(&mut panel, Button::Row(0));
    press(&mut panel, Button::Browse(Source::Recent));
    press(&mut panel, Button::Pick(1));
    assert_eq!(panel.data.streamer.edit.gift, "Other");
    assert!(panel.data.streamer.selected.is_none());
    assert_eq!(panel.data.streamer.rows, presets::starter_set());
    panel.reset_for_new_match();
    assert!(panel.data.streamer.recent_gifts.is_empty());
}

#[test]
fn gift_picker_and_tap_controls_fit_resized_windows_and_route_text_only_to_visible_fields() {
    for size in [
        WindowProfile::Details.minimum(),
        (444, 532),
        (888, 1064),
        (700, 530),
        (510, 970),
    ] {
        let mut panel = streamer_match();
        press(&mut panel, Button::Tab(Page::Editor));
        panel.dashboard_resized(size);
        let click = |panel: &mut CheatPanelState, r: super::super::PanelRect, target| {
            assert!(r.right() <= size.0 as f32 && r.bottom() <= size.1 as f32);
            panel.dashboard_pointer(size, r.x + r.w / 2., r.y + r.h / 2.);
            assert_eq!(panel.data.streamer.dashboard.hovered, Some(target));
            panel.dashboard_click(true);
            panel.dashboard_click(false);
        };
        let layout = Layout::new(size, &panel.data.streamer);
        for b in [
            Button::Browse(Source::Catalog),
            Button::Pick(9),
            Button::Likes,
        ] {
            click(&mut panel, layout.button(b), Target::Button(b));
        }
        for (field, input, expected) in [
            (Field::Threshold, "x234567", "100234"),
            (Field::Cooldown, "A02", "502"),
        ] {
            click(&mut panel, layout.field(field), Target::Field(field));
            assert_eq!(panel.dashboard_ime_rect(size), Some(layout.field(field)));
            panel.dashboard_text(input);
            assert_eq!(panel.data.streamer.edit.field(field), expected);
        }
        assert!(panel.data.streamer.edit.gift.is_empty());
    }
}

#[test]
fn viewer_gifts_distinguish_same_named_gifts_in_presets_chat_and_deliveries() {
    let mut panel = streamer_match();
    let s = &mut panel.data.streamer;
    let base = s.rows[0].clone();
    for (key, count) in [("#6246", 1), ("#16709", 2), ("#5655", 3), ("#5879", 4)] {
        s.rows.push(Preset {
            gift: key.into(),
            count,
            ..base.clone()
        });
    }
    s.select_mode(Mode::Custom);
    panel.refresh_gift_guide();
    let s = &panel.data.streamer;
    let guide = s.guide_text();
    for (i, label) in [
        "#6246 Thumbs Up",
        "#16709 Thumbs Up",
        "#5655 Rose",
        "Doughnut",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(s.trigger_label(&s.rows[i + 4]), *label);
        assert!(guide.contains(label));
    }

    press(&mut panel, Button::Start);
    acknowledge_start(&mut panel);
    let s = &mut panel.data.streamer;
    let mut now = Instant::now();
    for (id, count) in [(6246, 1), (16709, 2)] {
        let gift = Gift {
            name: "Thumbs Up".into(),
            id: Some(id),
            ..rose_gift(now)
        };
        s.feed
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .events
            .push_back(Event::Gift(gift, None));
        let delivery = s.poll(now, false).1.unwrap();
        assert_eq!(delivery.gift, format!("#{id} Thumbs Up"));
        assert_eq!(delivery.count, count);
        now += GAP;
    }
}
