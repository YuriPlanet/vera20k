//! Tests of the multiplayer setup room.

use super::*;

#[test]
fn online_campaign_layout_keeps_every_page_of_players_clear_of_controls() {
    for host in [true, false] {
        let dialog = SetupDialog {
            host,
            modern: true,
            flavor: SetupFlavor::Wol,
        };
        for (w, h) in [
            (640, 480),
            (800, 600),
            (1280, 720),
            (1440, 900),
            (1920, 1080),
        ] {
            let fitted = w > 800;
            let mut layout = MultiplayerSetupLayout::new(dialog, w, h, fitted);
            let sidebar = (layout.map_preview, layout.mode_label, layout.map_label);
            layout.arrange_campaign(dialog);
            let panels = layout.campaign.unwrap();
            // Four multi-line tasks still need the full briefing on the small shell.
            assert!(panels.briefing.h >= 214);
            let scale = layout.page.scale;
            let inside = |outer: RectPx, r: RectPx| {
                assert!(
                    r.w > 0
                        && r.h > 0
                        && r.x >= outer.x
                        && r.y >= outer.y
                        && r.x + r.w <= outer.x + outer.w
                        && r.y + r.h <= outer.y + outer.h,
                    "{w}x{h} {r:?} outside {outer:?}"
                );
            };
            let items = vec![RosterItem::Row; 30];
            let frame = layout.roster_frame();
            let scroll = roster_scroll(&items, frame);
            assert!(scroll.max_top > 0);
            let places = roster_page(&items, scroll.stops[scroll.max_top], frame);
            assert_eq!(places.last().unwrap().item, 29);
            layout.arrange_roster(&places, &std::array::from_fn(|_| None));
            layout.fit_team_bar(dialog, false, host);
            for (i, _) in places.iter().enumerate() {
                let panel = scale.scale_rect(panels.players);
                inside(panel, layout.roster_rows[i]);
                inside(panel, layout.status_rect(i).unwrap());
                inside(panel, layout.combos[i][0]);
                inside(panel, layout.combos[i][1]);
                assert!(layout.combos[i][0].x + layout.combos[i][0].w <= layout.combos[i][1].x);
            }
            let settings = scale.scale_rect(panels.settings);
            let screen = RectPx::new(0, 0, w, h);
            for panel in [
                panels.players,
                panels.briefing,
                panels.settings,
                panels.chat,
            ] {
                inside(screen, scale.scale_rect(panel));
                assert!(scale.scale_rect(panel).x + scale.scale_rect(panel).w <= sidebar.0.x);
            }
            inside(scale.scale_rect(panels.chat), layout.chat);
            inside(settings, layout.control_rect(DIFFICULTY).unwrap());
            if host {
                for id in [ROOM_SIZE, AUTO_READY, SEAT_MENU] {
                    inside(settings, layout.control_rect(id).unwrap());
                }
            } else {
                assert!(layout.auto_ready.is_none() && layout.seat_menu.is_none());
            }
            let mut open = MultiplayerSetupLayout::new_with_chat_log(dialog, w, h, fitted, true);
            open.arrange_campaign(dialog);
            assert_eq!(layout.chat_log, open.chat_log);
            assert!(!layout.chat_log_expanded());
            assert!(
                layout.chat_log.y
                    >= scale.scale_rect(panels.briefing).y + scale.scale_rect(panels.briefing).h
            );
            assert!(layout.chat_log.x >= settings.x + settings.w);
            assert_eq!(
                sidebar,
                (layout.map_preview, layout.mode_label, layout.map_label)
            );
        }
    }
}

#[test]
fn campaign_status_reuses_the_whole_side_cell_and_controls_hit_their_new_rects() {
    let mut view = vera_room_view();
    view.campaign = true;
    let status = SetupColumn::Country.control(0);
    view.combos.push(SetupCombo {
        id: status,
        row: 0,
        enabled: false,
        visible: true,
        selected: Some(0),
        choices: vec![SetupChoice {
            value: -1,
            text: "Ready".into(),
            swatch: None,
            greyed: false,
        }],
        list_w: 0,
    });
    for id in [DIFFICULTY, ROOM_SIZE] {
        view.trackbars.push(SetupTrackbar {
            id,
            value: 1,
            range: TrackbarRange::new(0, 2, 1),
            enabled: true,
            visible: true,
        });
    }
    let ui = MultiplayerSetupState::default();
    for (w, h) in [(640, 480), (800, 600), (1280, 720)] {
        let mut layout = MultiplayerSetupLayout::new(view.dialog, w, h, w > 800);
        layout.arrange_campaign(view.dialog);
        view.places = roster_page(&[RosterItem::Row], 0, layout.roster_frame());
        layout.arrange_roster(&view.places, &view.headers);
        let controller = widgets(&ui, &view, &layout);
        assert_eq!(
            controller.prop(view.page().dialog, status, Prop::TextInset),
            Some(&Value::Rect(RectPx::default())),
        );
        for id in [DIFFICULTY, ROOM_SIZE, CHAT] {
            let r = layout.control_rect(id).unwrap();
            let center = (r.x + r.w / 2, r.y + r.h / 2);
            assert_eq!(hit(&controller, center, false), Some(id), "{w}x{h} {id}");
        }
    }
}

#[test]
fn classic_and_lan_campaigns_keep_their_layout() {
    for (flavor, modern) in [(SetupFlavor::Lan, true), (SetupFlavor::Wol, false)] {
        let dialog = SetupDialog {
            host: true,
            modern,
            flavor,
        };
        let mut layout = MultiplayerSetupLayout::new(dialog, 800, 600, true);
        let original = (
            layout.chat_log,
            layout.control_rect(DIFFICULTY),
            layout.roster_area,
        );
        layout.arrange_campaign(dialog);
        assert!(layout.campaign.is_none());
        assert_eq!(
            original,
            (
                layout.chat_log,
                layout.control_rect(DIFFICULTY),
                layout.roster_area
            )
        );
    }
}

#[test]
fn chat_drawer_animates_upward_and_reverses_smoothly() {
    let rest = RectPx::new(120, 420, 520, 96);
    let expanded = RectPx::new(120, 40, 520, 476);
    let halfway = interpolate_chat_log(rest, expanded, 0.5);
    assert!(halfway.h > rest.h && halfway.h < expanded.h);
    assert_eq!(halfway.y + halfway.h, rest.y + rest.h);

    let start = Instant::now();
    let mut ui = MultiplayerSetupState::default();
    ui.set_chat_log_expanded(true, start);
    assert_eq!(ui.chat_log_expansion_progress(start), 0.0);
    let mid = start + crate::util::time::Duration::from_millis(120);
    let progress = ui.chat_log_expansion_progress(mid);
    assert!(progress > 0.5 && progress < 1.0);
    ui.set_chat_log_expanded(false, mid);
    assert_eq!(ui.chat_log_expansion_progress(mid), progress);
    assert_eq!(
        ui.chat_log_expansion_progress(mid + crate::util::time::Duration::from_millis(240)),
        0.0
    );
}

fn dialog(host: bool, flavor: SetupFlavor, modern: bool) -> SetupDialog {
    SetupDialog {
        host,
        flavor,
        modern,
    }
}

/// The room's widgets in a fresh shell controller.
fn widgets(
    ui: &MultiplayerSetupState,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
) -> DialogController {
    let mut controller = DialogController::default();
    sync(&mut controller, ui, view, layout, true);
    controller
}

/// The control of the top dialog at `x`, `y`: with `press`, the one a
/// press works, else the one whose help shows.
fn hit(controller: &DialogController, (x, y): (i32, i32), press: bool) -> Option<u16> {
    let root = controller.root_in(controller.top_id()?)?;
    control_at(controller.gui(), root, x, y, press)
}

#[test]
fn ping_bars_follow_the_round_trip_thresholds() {
    assert_eq!(ping_level(None), 0, "unknown is all grey");
    assert_eq!(ping_level(Some(0)), 4);
    assert_eq!(ping_level(Some(79)), 4);
    assert_eq!(ping_level(Some(80)), 3);
    assert_eq!(ping_level(Some(149)), 3);
    assert_eq!(ping_level(Some(150)), 2);
    assert_eq!(ping_level(Some(249)), 2);
    assert_eq!(ping_level(Some(250)), 1);
    assert_eq!(ping_level(Some(u16::MAX)), 1);
}

#[test]
fn host_room_heading_is_raised_two_pixels() {
    let layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let authored = layout_data::place("0xC2", layout.page.scale, 800, 600)
        .get(0x694)
        .expect("host heading");
    assert_eq!(layout.page.title.y, authored.y - 2);
}

#[test]
fn the_room_looks_for_each_maps_briefing_once() {
    let mut room = MultiplayerSetupState::default();
    assert!(room.first_briefing_check("normandy.yrm"));
    assert!(!room.first_briefing_check("NORMANDY.YRM"), "the same map");
    assert!(room.first_briefing_check("tour.yrm"));
    assert!(
        !room.first_briefing_check("normandy.yrm"),
        "back to the first"
    );
}

#[test]
fn the_host_can_start_after_its_room_rules_are_loaded() {
    let mut view = vera_room_view();
    view.start_rules_ready = false;
    assert!(!view.enabled(START));
    view.start_rules_ready = true;
    assert!(view.enabled(START));
}

/// A cell that opens its list still carries a draggable row: the press
/// opens the list, and a pointer that leaves past the threshold drags the
/// row instead. A faced cell used to lose the row.
#[test]
fn a_roster_row_that_opens_its_list_can_still_be_dragged() {
    let layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let row = 3u8;
    let id = SetupColumn::Player.control(usize::from(row));
    let mut view = vera_room_view();
    view.combos.push(SetupCombo {
        id,
        row,
        enabled: true,
        visible: true,
        selected: Some(0),
        choices: vec![
            SetupChoice {
                value: 0,
                text: "VERA:Open".into(),
                swatch: None,
                greyed: false,
            },
            SetupChoice {
                value: 1,
                text: "VERA:Closed".into(),
                swatch: None,
                greyed: false,
            },
        ],
        list_w: 0,
    });
    view.drag_rows.push(DragRow {
        row,
        group: SetupGroup::Players,
        may_watch: false,
    });
    assert!(roster_cell_faced(&view, view.combo(id).unwrap()));
    let props = props(&MultiplayerSetupState::default(), &view, &layout, id);
    assert!(
        props.contains(&(Prop::PressThrough, Value::Bool(false))),
        "the press opens the list: {props:?}"
    );
    assert!(
        props.contains(&(Prop::Draggable, Value::Bool(true))),
        "the row is carried once the pointer leaves: {props:?}"
    );
    assert!(
        props.contains(&(Prop::DragThreshold, Value::Int(ROW_DRAG_START))),
        "the click-to-drag threshold is set: {props:?}"
    );
}

/// The host's own row: its Player cell has only the host to choose, so
/// it opens nothing, yet the press on the name must still carry the row.
/// It used to pass the press through, so the host row could not be
/// dragged.
#[test]
fn the_hosts_own_one_choice_name_cell_still_drags_its_row() {
    let layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let row = 0u8;
    let id = SetupColumn::Player.control(usize::from(row));
    let mut view = vera_room_view();
    view.combos.push(SetupCombo {
        id,
        row,
        enabled: true,
        visible: true,
        selected: Some(0),
        choices: vec![SetupChoice {
            value: 0,
            text: "Host".into(),
            swatch: None,
            greyed: false,
        }],
        list_w: 0,
    });
    view.drag_rows.push(DragRow {
        row,
        group: SetupGroup::Players,
        may_watch: true,
    });
    let props = props(&MultiplayerSetupState::default(), &view, &layout, id);
    assert!(props.contains(&(Prop::PressThrough, Value::Bool(false))), "{props:?}");
    assert!(props.contains(&(Prop::Draggable, Value::Bool(true))), "{props:?}");
    assert!(props.contains(&(Prop::OpenAnywhere, Value::Bool(false))), "{props:?}");
}

#[test]
fn one_choice_roster_cells_stay_plain() {
    let view = vera_room_view();
    for column in [
        SetupColumn::Player,
        SetupColumn::Country,
        SetupColumn::Color,
        SetupColumn::Start,
        SetupColumn::Team,
    ] {
        let combo = SetupCombo {
            id: column.control(0),
            row: 0,
            enabled: false,
            visible: true,
            selected: Some(0),
            choices: vec![SetupChoice {
                value: 0,
                text: "Only choice".into(),
                swatch: (column == SetupColumn::Color).then_some(0),
                greyed: false,
            }],
            list_w: 0,
        };
        assert!(
            !roster_cell_faced(&view, &combo),
            "{column:?} has no choices to open and should stay plain"
        );
    }
}

#[test]
fn roster_choice_cells_get_faces_and_room_for_their_values() {
    let columns = RosterColumns::new(RectPx::new(0, 0, 400, 0));
    for column in [SetupColumn::Color, SetupColumn::Start, SetupColumn::Team] {
        let (_, width) = columns.cells[column as usize];
        assert!(width >= 38, "{column:?} face is too narrow: {width}px");
    }
    let combo = SetupCombo {
        id: SetupColumn::Team.control(0),
        row: 0,
        enabled: false,
        visible: true,
        selected: Some(0),
        choices: vec![
            SetupChoice {
                value: 0,
                text: "A".into(),
                swatch: None,
                greyed: false,
            },
            SetupChoice {
                value: 1,
                text: "B".into(),
                swatch: None,
                greyed: false,
            },
        ],
        list_w: 0,
    };
    assert!(roster_cell_faced(&vera_room_view(), &combo));
}

#[test]
fn roster_columns_move_width_from_player_to_side_without_moving_other_fields() {
    let columns = RosterColumns::across(0, ROSTER_W);
    let (team_x, team_w) = columns.cells[SetupColumn::Team as usize];
    assert!(
        team_x + team_w <= columns.w + 1,
        "Team should keep an inset from the group edge"
    );
    assert_eq!(columns.cells[SetupColumn::Player as usize], (52, 202));
    assert_eq!(columns.cells[SetupColumn::Country as usize], (258, 244));
    assert_eq!(columns.cells[SetupColumn::Color as usize], (506, 74));
    assert_eq!(columns.cells[SetupColumn::Start as usize], (584, 74));
    assert_eq!(columns.cells[SetupColumn::Team as usize], (662, 74));
    assert_eq!(columns.caption_w, 240);
    assert_eq!(columns.add_ai, (258, 155));
}

#[test]
fn roster_team_field_and_add_ai_keep_room_at_both_scales() {
    let view = vera_room_view();
    let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let places = [
        RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 1,
            y: ROSTER_TOP + ROSTER_HEADER_H,
            header: false,
            blank: false,
            first_in_group: true,
            last_in_group: true,
            span: RosterSpan::Full,
        },
    ];
    for (width, height, min_gap) in [(800, 600, 4), (1024, 768, 4), (1100, 825, 5), (1280, 720, 4), (1366, 768, 4), (1600, 900, 4), (1920, 1080, 4)] {
        let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, false);
        layout.arrange_roster(&places, &headers);
        let group = layout.group_boxes[0].unwrap();
        let team = layout.combos[1][SetupColumn::Team as usize];
        assert!(
            group.x + group.w - team.x - team.w >= min_gap,
            "{width}x{height}: Team field {team:?} should sit inside group {group:?}"
        );
        // The status slot before the name stays inside the box too, on
        // the narrowed 800x600 roster as well.
        let status = layout.status_rect(1).unwrap();
        assert!(status.x > group.x, "{width}x{height}: status {status:?} vs group {group:?}");
        let add_ai = layout.header_controls[0].1;
        assert!(
            add_ai.w >= 64,
            "{width}x{height}: Add AI face is too narrow: {add_ai:?}"
        );
    }
}

#[test]
fn roster_only_pairs_when_each_column_is_at_least_400_pixels_wide() {
    let just_too_narrow = RosterColumns::across(0, 2 * 399 + ROSTER_PAIR_GAP);
    let exactly_wide_enough = RosterColumns::across(0, 2 * 400 + ROSTER_PAIR_GAP);
    assert!(!just_too_narrow.pairs());
    assert!(exactly_wide_enough.pairs());
}

#[test]
fn roster_scrollbar_stays_beside_team_frames_and_chat_below_them() {
    for (width, height) in [(800, 600), (1280, 720)] {
        let mut layout = MultiplayerSetupLayout::new(
            dialog(true, SetupFlavor::Wol, true),
            width,
            height,
            true,
        );
        let mut headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] =
            std::array::from_fn(|_| None);
        headers[0] = Some(SetupHeader {
            group: SetupGroup::Team(0),
            member_colors: Vec::new(),
            caption: "Team A".into(),
            join: Some("Join".into()),
            join_help: None,
            join_enabled: true,
        });
        let places: Vec<_> = std::iter::once(RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        })
        .chain((0..8).map(|row| RosterPlace {
            item: row + 1,
            y: ROSTER_TOP + ROSTER_HEADER_H + row as i32 * ROSTER_ROW_H,
            header: false,
            blank: false,
            first_in_group: true,
            last_in_group: false,
            span: RosterSpan::Full,
        }))
        .collect();
        layout.arrange_roster(&places, &headers);

        let mut view = vera_room_view();
        view.roster_scroll = (30, 22);
        let scroll = layout
            .roster_scroll(&view)
            .and_then(|geometry| geometry.scrollbar)
            .expect("30 entries need the reserved scrollbar");
        let frame = layout.group_boxes[0].expect("the Team A frame");
        let scale = layout.page.scale;
        let expected_frame_gap = scale
            .scale_rect(RectPx::new(0, 0, ROSTER_SCROLL_FRAME_GAP, 1))
            .w;
        assert!(
            scroll.x - (frame.x + frame.w) >= expected_frame_gap,
            "{width}x{height}: scrollbar should stay outside the team frame"
        );
        assert!(layout.chat_log.y >= frame.y + frame.h);
        assert!(layout.chat_log.x <= scroll.x);
    }
}

/// A header's Join button is as wide as its word (at least the minimum)
/// and kept inside its group box, centred on the header.
#[test]
fn a_header_join_button_is_word_sized_and_inside_its_box() {
    let mut layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let mut headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let header = |join: &str| SetupHeader {
        group: SetupGroup::Team(0),
        member_colors: Vec::new(),
        caption: "Team A".into(),
        join: Some(join.into()),
        join_help: None,
        join_enabled: true,
    };
    headers[0] = Some(header("Join"));
    let places = [RosterPlace {
        item: 0,
        y: ROSTER_TOP,
        header: true,
        blank: false,
        first_in_group: false,
        last_in_group: false,
        span: RosterSpan::Full,
    }];
    layout.arrange_roster(&places, &headers);
    let short = layout.header_controls[0].0;
    let group = layout.group_boxes[0].expect("the header's box");
    assert_eq!(short.w, ROSTER_JOIN_MIN_W);
    assert_eq!(short.h, ROSTER_JOIN_H);
    assert_eq!(short.x + short.w, group.x + group.w - ROSTER_JOIN_INSET);
    assert_eq!(
        short.y + short.h / 2,
        ROSTER_TOP + ROSTER_HEADER_H / 2,
        "centred on the header"
    );
    headers[0] = Some(header("Warten beenden"));
    layout.arrange_roster(&places, &headers);
    assert!(
        layout.header_controls[0].0.w > short.w,
        "a long word widens it"
    );
}

/// In a room whose groups stand two abreast, a header without Add AI (the
/// spectators') runs its caption on to its Watch button instead of keeping
/// the half column's narrowed caption width; a team's keeps it.
#[test]
fn a_spectators_caption_runs_to_its_watch_button_in_a_half_column() {
    // The reported room's client area, and a wide one with room to spare.
    for (width, height) in [(1419, 793), (2560, 1080)] {
        let mut layout =
            MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), width, height, true);
        let pairs = layout.roster_frame().pairs;
        assert!(pairs, "{width}x{height} stands groups two abreast");
        let mut headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
        let header = |group, caption: &str| SetupHeader {
            group,
            member_colors: Vec::new(),
            caption: caption.into(),
            join: Some("Watch".into()),
            join_help: None,
            join_enabled: true,
        };
        headers[0] = Some(header(SetupGroup::Team(0), "Team A (1)"));
        let caption = "Spectators (0)";
        headers[1] = Some(header(SetupGroup::Spectators, caption));
        let place = |item, span| RosterPlace {
            item,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span,
        };
        let places = [place(0, RosterSpan::Left), place(1, RosterSpan::Right)];
        layout.arrange_roster(&places, &headers);

        let scale = layout.page.scale;
        let narrowed = |span| {
            let half = layout.roster_columns.span(span);
            let caption = RectPx::new(half.x, ROSTER_TOP, half.caption_w, ROSTER_HEADER_H);
            scale.scale_rect(caption).w
        };
        let team = layout.combos[0][0];
        let spectators = layout.combos[1][0];
        let watch = layout.header_controls[1].0;
        let kept = narrowed(RosterSpan::Left);
        assert_eq!(team.w, kept, "a team keeps its caption before Add AI");
        assert!(
            spectators.w > narrowed(RosterSpan::Right),
            "the spectators' caption {spectators:?} is wider than the half column caption"
        );
        assert!(
            spectators.x + spectators.w < watch.x,
            "the caption {spectators:?} ends before Watch {watch:?}"
        );
    }
}

/// The name inset stays the same with locale flags enabled because the
/// room no longer draws player country flags.
#[test]
fn roster_names_keep_flag_space_for_the_player_name() {
    let layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let mut view = vera_room_view();
    let icon = |locale| SetupRowIcon {
        country: None,
        host: false,
        accepted: false,
        badge: None,
        busy: None,
        ai: false,
        ping_ms: None,
        locale,
        local: false,
    };
    view.row_icons[0] = Some(icon(Some(2)));
    view.row_icons[1] = Some(icon(None));
    view.country_flags = true;
    assert_eq!(layout.name_inset(&view, 0), layout.name_inset(&view, 1));
    assert_eq!(layout.name_inset(&view, 0).x, NAME_INSET);
    view.country_flags = false;
    assert_eq!(layout.name_inset(&view, 0).x, NAME_INSET);
}

#[test]
fn chat_log_is_visible_at_reference_size_and_opens_upward_short_of_the_roster() {
    let dialog = dialog(true, SetupFlavor::Wol, true);
    for (width, height, responsive) in [(800, 600, false), (1024, 768, false), (1280, 720, true), (1366, 768, true), (1600, 900, true), (1920, 1080, true)] {
        let collapsed = MultiplayerSetupLayout::new(dialog, width, height, responsive);
        let expanded =
            MultiplayerSetupLayout::new_with_chat_log(dialog, width, height, responsive, true);

        let resting_log_h = collapsed
            .page
            .scale
            .scale_rect(RectPx::new(0, 0, 10, CHAT_LOG_REST_H))
            .h;
        // Rounded to a pixel: the frame spacing may take one off.
        assert!(collapsed.chat_log.h.abs_diff(resting_log_h) <= 1, "{width}x{height}: {} vs {resting_log_h}", collapsed.chat_log.h);
        // The open drawer is about twice the resting panel and keeps the
        // roster's upper half in view; it used to reach the roster top.
        let open_log_h = collapsed
            .page
            .scale
            .scale_rect(RectPx::new(0, 0, 10, CHAT_LOG_OPEN_H))
            .h;
        assert!(expanded.chat_log.h.abs_diff(open_log_h) <= 2, "{}", expanded.chat_log.h);
        assert!(expanded.chat_log.x >= expanded.roster_area.x);
        assert!(
            expanded.chat_log.x + expanded.chat_log.w
                <= expanded.roster_area.x + expanded.roster_area.w
        );
        assert!(expanded.chat_log.y > expanded.roster_area.y + expanded.roster_area.h / 3);
        assert!(expanded.chat_log.y + expanded.chat_log.h < expanded.chat.y);
        assert_eq!(expanded.roster_bottom, collapsed.roster_bottom);
        assert_eq!(expanded.roster_area.h, collapsed.roster_area.h);
        assert!(expanded.roster_columns.w > 500);
        assert!(collapsed.chat_hover_area_contains(
            collapsed.chat.x + collapsed.chat.w / 2,
            collapsed.chat.y + collapsed.chat.h / 2,
        ));
        assert!(!collapsed.chat_hover_area_contains(0, 0));
        for layout in [&collapsed, &expanded] {
            let team_bar = layout.team_bar.expect("modern host team bar");
            // The box's top edge lines up with the resting chat log's.
            assert!(
                team_bar.y.abs_diff(collapsed.chat_log.y) <= 1,
                "{width}x{height}: team bar top {}, chat log top {}",
                team_bar.y,
                collapsed.chat_log.y
            );
            assert!(team_bar.x + team_bar.w <= layout.chat_log.x);
            // push_new_edit paints its frame 2px above and 3px below
            // the logical chat rect. Compare the team bar with that
            // visible edge, allowing one pixel for scaled rounding.
            let chat_frame = layout.page.scale.derive_rect(layout.chat, |chat| {
                RectPx::new(chat.x - 2, chat.y - 2, chat.w + 5, chat.h + 5)
            });
            let team_bar_bottom = team_bar.y + team_bar.h;
            let chat_frame_bottom = chat_frame.y + chat_frame.h;
            assert!(
                team_bar_bottom + 1 == chat_frame_bottom,
                "team bar bottom {team_bar_bottom}, painted chat frame bottom {chat_frame_bottom}"
            );
        }
        assert!(expanded.chat_hover_area_contains(
            expanded.chat_log.x + expanded.chat_log.w / 2,
            expanded.chat_log.y + expanded.chat_log.h / 2,
        ));
        assert!(expanded.chat_hover_area_contains(
            expanded.chat.x + expanded.chat.w / 2,
            expanded.chat.y + expanded.chat.h / 2,
        ));
        assert!(!expanded.chat_hover_area_contains(0, 0));
    }
}

#[test]
fn room_country_flag_image_is_hidden_even_when_locale_flags_are_available() {
    let mut view = vera_room_view();
    view.country_flags = true;
    view.row_icons[0] = Some(SetupRowIcon {
        country: None,
        host: false,
        accepted: false,
        badge: None,
        busy: None,
        ai: false,
        ping_ms: None,
        locale: Some(2),
        local: false,
    });
    let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    assert_eq!(control_rect(&view, &layout, ROW_COUNTRY), None);
}

/// VERA's roster shows the game's accepted icon in the status slot before
/// a ready player's name, the slot the busy hourglass takes: a player is
/// never both. A row that is neither ready nor busy leaves it empty.
#[test]
fn the_status_slot_shows_ready_or_busy_before_the_name() {
    let mut view = vera_room_view();
    let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    let mut icon = SetupRowIcon {
        country: None,
        host: false,
        accepted: true,
        badge: None,
        busy: None,
        ai: false,
        ping_ms: None,
        locale: None,
        local: false,
    };
    let status = layout.status_rect(0);
    view.row_icons[0] = Some(icon.clone());
    assert_eq!(control_rect(&view, &layout, ROW_STATUS), status);
    icon.accepted = false;
    icon.busy = Some(RoomBusy::ScoreScreen);
    view.row_icons[0] = Some(icon.clone());
    assert_eq!(control_rect(&view, &layout, ROW_STATUS), status);
    icon.busy = None;
    view.row_icons[0] = Some(icon);
    assert_eq!(control_rect(&view, &layout, ROW_STATUS), None);
    let player = layout.combos[0][SetupColumn::Player as usize];
    assert!(status.is_some_and(|slot| slot.x + slot.w <= player.x), "{status:?} {player:?}");
}
/// The host's team bar shows Auto-ready on its own row between the sliders
/// and the lists; the lists stay inside the bar. It is greyed unless the
/// host may switch it.
#[test]
fn the_host_team_bar_shows_auto_ready_as_the_room_has_it() {
    let mut view = vera_room_view();
    view.auto_ready = AutoReadyView {
        checked: true,
        switchable: false,
    };
    let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    let bar = layout.team_bar.expect("host team bar");
    let check = layout.control_rect(AUTO_READY).expect("Auto-ready checkbox");
    let menu = layout.seat_menu.expect("host's list");
    assert!(check.y >= bar.y && check.y + check.h <= menu.y, "{check:?} {menu:?}");
    assert!(menu.y + menu.h <= bar.y + bar.h, "{menu:?} {bar:?}");
    assert!(!view.enabled(AUTO_READY));
    let on = props(&MultiplayerSetupState::default(), &view, &layout, AUTO_READY);
    assert!(on.contains(&(Prop::Checked, Value::Bool(true))), "{on:?}");
    assert_eq!(room_help_key(&view, AUTO_READY).as_deref(), Some("VERA:AutoReadyHelp"));
    view.auto_ready = AutoReadyView {
        checked: false,
        switchable: true,
    };
    assert!(view.enabled(AUTO_READY));
    let off = props(&MultiplayerSetupState::default(), &view, &layout, AUTO_READY);
    assert!(off.contains(&(Prop::Checked, Value::Bool(false))), "{off:?}");
}

/// A guest whose room waits for its own ready gets a star to click on its
/// row, faint until it accepts; the click is the ready toggle.
#[test]
fn a_manual_room_gives_the_guest_its_ready_star() {
    let mut view = vera_room_view();
    let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    assert_eq!(control_rect(&view, &layout, READY_STAR), None);
    let row = 1;
    view.row_icons[row] = Some(SetupRowIcon {
        country: None,
        host: false,
        accepted: false,
        badge: None,
        busy: None,
        ai: false,
        ping_ms: None,
        locale: None,
        local: true,
    });
    assert_eq!(row_status(&view, row), Some((false, false, false)));
    view.ready_star = Some(row);
    view.accept_enabled = true;
    assert_eq!(control_rect(&view, &layout, READY_STAR), layout.status_rect(row));
    assert!(view.enabled(READY_STAR));
    assert_eq!(row_status(&view, row), Some((false, false, true)));
    assert_eq!(
        action(&view, RoomBox::GameOptions, PageEvent::Activated(READY_STAR)),
        Some(SetupAction::ToggleReady)
    );
}

/// VERA's guest has an Accept where the host has Start, which reads Ready
/// (pressed) once accepted and toggles like the row star in a room whose
/// guests accept themselves; elsewhere it only shows the guest's state.
#[test]
fn the_guest_accept_button_follows_the_ready_star() {
    for flavor in [SetupFlavor::Wol, SetupFlavor::Lan] {
        let mut view = vera_room_view();
        view.dialog = dialog(false, flavor, true);
        view.ready_label = Some("Ready".into());
        let host = MultiplayerSetupLayout::new(dialog(true, flavor, true), 800, 600, false);
        let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
        let accept = layout.control_rect(ACCEPT).expect("guest Accept");
        let start = host.control_rect(START).expect("host Start");
        assert_eq!((accept.x, accept.y), (start.x, start.y), "{flavor:?}");
        assert!(layout.control_rect(GAME_OPTIONS).is_some_and(|options| options.y > accept.y));
        let ui = MultiplayerSetupState::default();
        let label = |view: &SetupView| {
            props(&ui, view, &layout, ACCEPT).into_iter().find_map(|(prop, value)| {
                matches!(prop, Prop::Label).then_some(value)
            })
        };
        // An auto room: the button only shows the state.
        view.accept_enabled = true;
        assert!(!view.enabled(ACCEPT));
        assert_eq!(accept_button(&view), Some(("GUI:Accept".into(), false)));
        view.local_ready = true;
        view.accept_enabled = false;
        assert!(!view.enabled(ACCEPT));
        assert_eq!(label(&view), Some(Value::Text("Ready".into())));
        // A manual or delayed room: Accept, then Ready to take back, also
        // while the guest's own row is scrolled off the page.
        view.ready_toggle = true;
        assert!(view.enabled(ACCEPT));
        view.ready_star = Some(1);
        assert!(view.enabled(ACCEPT));
        assert_eq!(accept_button(&view), Some(("Ready".into(), true)));
        assert_eq!(room_help_key(&view, ACCEPT).as_deref(), Some("VERA:ReadyStarHelp"));
        view.local_ready = false;
        assert!(!view.enabled(ACCEPT), "nothing to accept yet");
        view.accept_enabled = true;
        assert!(view.enabled(ACCEPT));
        assert_eq!(label(&view), Some(Value::Text("GUI:Accept".into())));
        assert_eq!(
            action(&view, RoomBox::GameOptions, PageEvent::Activated(ACCEPT)),
            Some(SetupAction::ToggleReady)
        );
        view.ready_star = None;
        view.ready_toggle = false;
        assert_eq!(room_help_key(&view, ACCEPT).as_deref(), Some("VERA:AcceptAutoHelp"));
    }
    // gamemd's own guest dialogs keep their Accept.
    let mut native = vera_room_view();
    native.dialog = dialog(false, SetupFlavor::Wol, false);
    native.accept_enabled = true;
    assert!(native.enabled(ACCEPT));
    assert_eq!(accept_button(&native), None);
    assert_eq!(
        action(&native, RoomBox::GameOptions, PageEvent::Activated(ACCEPT)),
        Some(SetupAction::Accept)
    );
}

/// VERA's room greys Start until every person is ready, and the host's
/// countdown runs five seconds, then says the match starts.
#[test]
fn start_waits_for_everyone_ready_and_its_countdown() {
    let mut view = vera_room_view();
    view.players_ready = false;
    assert!(!view.enabled(START));
    view.players_ready = true;
    assert!(view.enabled(START));

    let mut ui = MultiplayerSetupState::default();
    let start = Instant::now();
    assert!(ui.toggle_start_countdown(start));
    assert_eq!(ui.start_countdown_left(start), Some(START_COUNTDOWN_SECS));
    let almost = start + crate::util::time::Duration::from_millis(4_900);
    assert_eq!(ui.poll_start_countdown(almost).0, false);
    let due = start + crate::util::time::Duration::from_secs(START_COUNTDOWN_SECS);
    assert_eq!(ui.poll_start_countdown(due), (true, None));
    assert_eq!(ui.start_countdown_left(due), None);
    // A second press cancels a running countdown.
    assert!(ui.toggle_start_countdown(due));
    assert!(!ui.toggle_start_countdown(due));
    assert_eq!(ui.poll_start_countdown(due).0, false);

    // The chat counts every second down once: 5, 4, 3, 2, 1, then nothing.
    let mut told = Vec::new();
    assert!(ui.toggle_start_countdown(start));
    for tenth in 0..=55 {
        let now = start + crate::util::time::Duration::from_millis(tenth * 100);
        told.extend(ui.countdown_tick(now));
    }
    assert_eq!(told, [5, 4, 3, 2, 1]);
}

/// Signal occupies a fixed left slot without changing its scaled size:
/// the 800x600 placement stays as-is, while wide layouts move the existing
/// bars left of the name.
#[test]
fn roster_ping_uses_a_fixed_left_slot_at_every_size() {
    let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let places = [
        RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 1,
            y: ROSTER_TOP + ROSTER_HEADER_H,
            header: false,
            blank: false,
            first_in_group: true,
            last_in_group: true,
            span: RosterSpan::Full,
        },
    ];
    let mut expected_name_inset = None;
    for (width, height) in [(800, 600), (1280, 720), (1920, 1080)] {
        let mut layout = MultiplayerSetupLayout::new(
            dialog(true, SetupFlavor::Wol, true),
            width,
            height,
            width >= 1280,
        );
        layout.arrange_roster(&places, &headers);
        let ping = layout.ping_rect(1).expect("the row's ping");
        let player = layout.combos[1][SetupColumn::Player as usize];
        // The last slot before the face, after the status and the rank.
        let after_rank = layout.page.scale.derive_rect(player, |player| {
            RectPx::new(player.x - ROW_ICON_PITCH, player.y, ROW_ICON_W, player.h)
        });
        assert_eq!(ping.x, after_rank.x, "{width}x{height}");
        assert_eq!(ping.y, player.y, "{width}x{height}");
        assert_eq!(ping.h, player.h, "{width}x{height}");
        assert_eq!(
            ping.w,
            layout
                .page
                .scale
                .scale_rect(RectPx::new(0, 0, ROW_ICON_W, 0))
                .w,
            "the ping keeps its normal scaled width at {width}x{height}"
        );
        let name_inset = layout.name_inset(&vera_room_view(), 1).x;
        assert_eq!(name_inset, NAME_INSET, "{width}x{height}");
        assert_eq!(expected_name_inset.get_or_insert(name_inset), &name_inset);
    }
}

#[test]
fn roster_icon_slots_stay_on_the_row_at_scaled_size() {
    let view = vera_room_view();
    let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let places = [
        RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 1,
            y: ROSTER_TOP + ROSTER_HEADER_H,
            header: false,
            blank: false,
            first_in_group: true,
            last_in_group: true,
            span: RosterSpan::Full,
        },
    ];
    for (width, height) in [(800, 600), (1100, 825)] {
        let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, false);
        layout.arrange_roster(&places, &headers);
        let player = layout.combos[1][SetupColumn::Player as usize];
        assert_eq!(
            layout.status_rect(1).unwrap().x,
            layout
                .page
                .scale
                .derive_rect(player, |p| RectPx::new(p.x - 3 * ROW_ICON_PITCH, p.y, ROW_ICON_W, p.h))
                .x
        );
        assert!(layout.row_rank[1].x < player.x);
        for icon in [
            layout.status_rect(1).unwrap(),
            layout
                .badge_rect(&view, SetupColumn::Player.control(1))
                .unwrap_or(layout.row_rank[1]),
            layout.locale_flag_rect(1).unwrap(),
        ] {
            assert_eq!(icon.y, player.y, "{width}x{height}: {icon:?} vs {player:?}");
            assert_eq!(icon.h, player.h, "{width}x{height}: {icon:?} vs {player:?}");
        }
    }
}

#[test]
fn side_emblems_are_vertically_centered_in_group_cell_interiors() {
    let view = vera_room_view();
    let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let places = [
        RosterPlace {
            item: 0,
            y: ROSTER_TOP,
            header: true,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 1,
            y: ROSTER_TOP + ROSTER_HEADER_H,
            header: false,
            blank: false,
            first_in_group: true,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 2,
            y: ROSTER_TOP + ROSTER_HEADER_H + ROSTER_ROW_H,
            header: false,
            blank: false,
            first_in_group: false,
            last_in_group: false,
            span: RosterSpan::Full,
        },
        RosterPlace {
            item: 3,
            y: ROSTER_TOP + ROSTER_HEADER_H + 2 * ROSTER_ROW_H,
            header: false,
            blank: false,
            first_in_group: false,
            last_in_group: true,
            span: RosterSpan::Full,
        },
    ];
    let mut layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    layout.arrange_roster(&places, &headers);

    for (position, expected_offset) in [(1, 2), (2, 2), (3, 2)] {
        assert_eq!(
            layout.side_picture[position].y - layout.roster_rows[position].y,
            expected_offset,
            "row {position} should center its visible emblem inside the framed cell"
        );
    }
}

#[test]
fn side_emblem_offsets_follow_each_visible_group_on_every_scroll_page() {
    let items: Vec<_> = (0..5)
        .flat_map(|_| {
            std::iter::once(RosterItem::Header(SetupGroup::Team(0))).chain(
                std::iter::repeat_n(RosterItem::Row, 3)
                    .chain(std::iter::repeat_n(RosterItem::Blank, 2)),
            )
        })
        .collect();
    let headers: [Option<SetupHeader>; MODERN_SETUP_ROWS] = std::array::from_fn(|_| None);
    let view = vera_room_view();

    for (width, height) in [(800, 600), (1280, 720)] {
        let mut layout = MultiplayerSetupLayout::new(view.dialog, width, height, true);
        layout.fit_team_bar(view.dialog, true, true);
        let frame = layout.roster_frame();
        for top in 0..items.len() {
            let places = roster_page(&items, top, frame);
            layout.arrange_roster(&places, &headers);

            for (position, place) in places
                .iter()
                .enumerate()
                .filter(|(_, place)| !place.header && !place.blank)
            {
                let team = place.item / 6;
                let group_rows: Vec<_> = places
                    .iter()
                    .filter(|row| !row.header && !row.blank && row.item / 6 == team)
                    .collect();
                let first_y = group_rows.iter().map(|row| row.y).min().unwrap();
                let last_y = group_rows.iter().map(|row| row.y).max().unwrap();
                let first_row = place.first_in_group && place.y == first_y;
                let last_row = place.last_in_group && place.y == last_y;
                let _ = (first_row, last_row);
                let row_offset = 2;
                let expected_y = layout
                    .page
                    .scale
                    .scale_rect(RectPx::new(0, place.y + row_offset, 0, 0))
                    .y;
                assert_eq!(
                    layout.side_picture[position].y, expected_y,
                    "{width}x{height}, page top {top}, team {team}, row {place:?}"
                );
            }
        }
    }
}

/// The chat log keeps following its last row through a hover expansion
/// and back, while a transcript the player scrolled up stays put.
#[test]
fn chat_log_follows_the_bottom_through_drawer_resizes() {
    let view = vera_room_view();
    let dialog = view.dialog;
    let resting = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, false, false);
    let drawer = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, false, true);
    let mut ui = MultiplayerSetupState::default();
    let mut controller = DialogController::default();
    sync(&mut controller, &ui, &view, &resting, true);
    let page = dialog.page().dialog;
    let log = controller.control(page, CHAT_LOG).expect("the chat log");
    for n in 0..40u16 {
        let line = crate::ui::lan_shell::LanChatLine {
            text: format!("line {n}").encode_utf16().collect(),
            color: 0,
        };
        ui.chat.append_message(
            line,
            400,
            |_| 10,
            crate::ui::lan_shell::log_to(controller.gui_mut(), Some(log)),
        );
    }
    let at_bottom = |controller: &DialogController| {
        let gui = controller.gui();
        let view = gui.list_view(log).expect("log view");
        let geometry = gui.list_geometry(log).expect("log geometry");
        (view.top, geometry.max_top)
    };
    let (top, max) = at_bottom(&controller);
    assert_eq!(top, max, "new lines follow the resting log");
    for layout in [&drawer, &resting, &drawer, &resting] {
        sync(&mut controller, &ui, &view, layout, true);
        let (top, max) = at_bottom(&controller);
        assert_eq!(top, max, "the log still shows its last row");
    }
    controller
        .gui_mut()
        .set(log, Prop::Top, Value::Int(3))
        .unwrap();
    for layout in [&drawer, &resting] {
        sync(&mut controller, &ui, &view, layout, true);
        assert_eq!(at_bottom(&controller).0, 3, "a scrolled-up log stays put");
    }
}

/// Only the drawer and its editor open the chat: the roster's cells above
/// a resting drawer, even in its columns, do not.
#[test]
fn roster_cells_above_a_resting_drawer_do_not_open_it() {
    let dialog = dialog(true, SetupFlavor::Wol, true);
    let rest = MultiplayerSetupLayout::new_with_chat_log(dialog, 1024, 768, true, false);
    let (x, over_roster) = (rest.chat_log.x + 10, rest.roster_area.y + 10);
    assert!(
        over_roster < rest.chat_log.y,
        "the roster lies above the drawer"
    );
    assert!(!rest.chat_hover_area_contains(x, over_roster));
    assert!(rest.chat_hover_area_contains(x, rest.chat_log.y + 2));
    assert!(rest.chat_hover_area_contains(x, rest.chat.y + 2));
}

/// The LAN room's chat row is the online room's: the same input, and the
/// send key where the online room's emote button is, clear of the input.
#[test]
fn lan_chat_row_matches_the_online_room_at_every_size() {
    for (w, h) in [(800, 600), (1024, 768), (1280, 720), (1920, 1080)] {
        for host in [true, false] {
            let online =
                MultiplayerSetupLayout::new(dialog(host, SetupFlavor::Wol, true), w, h, true);
            let lan_dialog = dialog(host, SetupFlavor::Lan, true);
            let lan = MultiplayerSetupLayout::new(lan_dialog, w, h, true);
            let at = format!("{w}x{h} host={host}");
            let review = lan.lan_ai_rect(lan_dialog, LAN_AI_REVIEW);
            let input = lan.chat_text(lan_dialog);
            if let Some(review) = review.filter(|review| review.y != online.chat.y) {
                // Their own row, off the foot of the log and over the edit.
                assert_eq!(input, online.chat, "{at}: input");
                let (log, whole) = (lan.chat_log, online.chat_log);
                assert_eq!((log.x, log.y, log.w), (whole.x, whole.y, whole.w), "{at}: log");
                assert!(log.y + log.h < review.y, "{at}: AI row clears the log");
                assert!(review.y + review.h <= input.y, "{at}: AI row clears the input");
                assert!(lan.chat_visible_rows() >= 3, "{at}: the log stays readable");
            } else if let Some(review) = review {
                assert_eq!(lan.chat_log, online.chat_log, "{at}: log");
                assert_eq!(input.x,online.chat.x);
                assert_eq!(input.y,online.chat.y);
                assert!(input.x+input.w<=review.x,"{at}: AI controls clear input");
            } else {
                assert_eq!(lan.chat_text(lan_dialog),online.chat,"{at}: input");
            }
            assert_eq!(lan.chat_send(lan_dialog), online.emote, "{at}: send key");
            let input = lan.chat_text(lan_dialog);
            let key = lan.chat_send(lan_dialog).expect("the LAN send key");
            assert!(
                input.x + input.w <= key.x,
                "{at}: the key is clear of the input"
            );
        }
    }
}

/// Every seated row's Side cell gets its own side picture: the nodes are
/// found by their id, not by a per-row count that assumed two icons.
#[test]
fn every_roster_row_shows_its_side_picture() {
    let mut view = vera_room_view();
    let rows = 4;
    for row in 0..rows {
        view.row_icons[row] = Some(SetupRowIcon {
            country: Some(format!("side{row}.pcx")),
            host: false,
            accepted: false,
            badge: None,
            busy: None,
            ai: false,
            ping_ms: None,
            locale: None,
            local: false,
        });
    }
    let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    let ui = MultiplayerSetupState::default();
    let mut controller = DialogController::default();
    sync(&mut controller, &ui, &view, &layout, true);
    let icons = ui.room_nodes.get().icons.expect("the icons panel");
    for row in 0..rows {
        let id = i32::from(ROW_FLAG + row as u16);
        let node = controller
            .gui()
            .tree()
            .children(icons)
            .expect("icon nodes")
            .iter()
            .copied()
            .find(|node| controller.gui().id_of(*node) == Some(id))
            .expect("the row's side picture node");
        let art = controller.gui().get(node, Prop::Art).ok().flatten();
        let expected = format!("side{row}.pcx");
        assert!(
            matches!(art, Some(Value::Text(text)) if text == &expected),
            "row {row}: {art:?}"
        );
    }
}

/// VERA's online room for its host, with nothing in it.
fn vera_room_view() -> SetupView {
    SetupView {
        campaign: false,
        first_row: 0,
        row_count: 8,
        pages: vec![0],
        places: Vec::new(),
        page_len: 8,
        country_flags: false,
        roster_scroll: (0, 0),
        dialog: dialog(true, SetupFlavor::Wol, true),
        locked: false,
        short_game_locked: false,
        team_header: true,
        accept_enabled: false,
        start_rules_ready: true,
        players_ready: true,
        start_label: None,
        start_requested: false,
        auto_ready: Default::default(),
        ready_star: None,
        ready_toggle: false,
        local_ready: false,
        ready_label: None,
        combos: Vec::new(),
        trackbars: Vec::new(),
        checks: [false; 5],
        session_checks: [false; 5],
        room_checks: [false; ROOM_CHECKBOXES.len()],
        vera_pathfinding: true,
        offers_takeover: true,
        row_icons: std::array::from_fn(|_| None),
        headers: std::array::from_fn(|_| None),
        lobby_enabled: false,
        drag_rows: Vec::new(),
        mode_label: String::new(),
        map_label: String::new(),
        selected_map_index: None,
        cooperative: false,
        cooperative_description: None,
    }
}

#[test]
fn accept_prompt_flash_starts_off_stops_and_restarts_at_its_own_phase() {
    let mut ui = MultiplayerSetupState::default();
    let now = Instant::now();
    assert!(!ui.accept_highlight(true, now));
    assert!(ui.accept_highlight(true, now + std::time::Duration::from_millis(1000)));
    assert!(!ui.accept_highlight(false, now + std::time::Duration::from_millis(1500)));
    assert!(!ui.accept_highlight(true, now + std::time::Duration::from_millis(1600)));
    assert!(ui.accept_highlight(true, now + std::time::Duration::from_millis(2600)));
}

#[test]
fn only_an_unlocked_online_host_can_reopen_the_map_picker_during_a_campaign() {
    let mut view = vera_room_view();
    view.campaign = true;
    assert!(view.enabled(CHOOSE_MAP));
    view.locked = true;
    assert!(!view.enabled(CHOOSE_MAP));
    view.locked = false;
    view.dialog.host = false;
    assert!(!view.enabled(CHOOSE_MAP));
    view.dialog = dialog(true, SetupFlavor::Lan, true);
    assert!(!view.enabled(CHOOSE_MAP));
}

#[test]
fn only_the_vera_room_relabels_customize_battle() {
    for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
        assert_eq!(
            dialog(true, flavor, true).button_label(CHOOSE_MAP),
            Some("VERA:ChooseMap")
        );
        assert_eq!(dialog(true, flavor, false).button_label(CHOOSE_MAP), None);
    }
    assert_eq!(
        dialog(true, SetupFlavor::Wol, true).button_label(START),
        None
    );
}

#[test]
fn pathfinder_checkbox_shows_the_host_choice_and_only_the_host_can_toggle_it() {
    for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
        let mut view = vera_room_view();
        let page = RoomBox::GameOptions;
        let toggle =
            |view: &SetupView, on| action(view, page, PageEvent::Toggled(VERA_PATHFINDING, on));
        let ui = MultiplayerSetupState {
            game_options: true,
            ..Default::default()
        };
        for enabled in [true, false] {
            view.vera_pathfinding = enabled;
            view.dialog = dialog(true, flavor, true);
            assert_eq!(toggle(&view, enabled), None);
            assert_eq!(
                toggle(&view, !enabled),
                Some(SetupAction::Toggle {
                    control: VERA_PATHFINDING
                })
            );
            view.locked = true;
            assert_eq!(toggle(&view, !enabled), None);
            view.locked = false;
            view.dialog = dialog(false, flavor, true);
            let help = if view.dialog.wol() {
                "VERA:PathfindingOnlineHelp"
            } else {
                game_options::PATHFINDING_HELP
            };
            assert_eq!(
                tooltip_key(view.dialog, VERA_PATHFINDING).as_deref(),
                Some(help)
            );
            assert_eq!(toggle(&view, !enabled), None);
            let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
            let controller = widgets(&ui, &view, &layout);
            let root = controller.root_in(GAME_OPTIONS_BOX).unwrap();
            let gui = controller.gui();
            let node = gui.find_id(root, i32::from(VERA_PATHFINDING)).unwrap();
            assert_eq!(
                gui.get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(true))
            );
            assert_eq!(
                gui.get(node, Prop::Enabled).unwrap(),
                Some(&Value::Bool(false))
            );
            assert_eq!(
                gui.get(node, Prop::Checked).unwrap(),
                Some(&Value::Bool(enabled))
            );
        }
    }
}

#[test]
fn unit_rebalance_checkbox_shows_help_and_only_the_host_can_toggle_it() {
    room_checkbox_shows_help_and_only_the_host_can_toggle_it(
        UNIT_REBALANCE,
        game_options::UNIT_REBALANCE_HELP,
    );
}

#[test]
fn dropships_checkbox_shows_help_and_only_the_host_can_toggle_it() {
    room_checkbox_shows_help_and_only_the_host_can_toggle_it(
        DROPSHIP_LOADOUT,
        game_options::DROPSHIP_LOADOUT_HELP,
    );
}

/// A lobby refuses options it does not know, so an online room shows Computer
/// Takeover only where the lobby takes it. The help says what each room does.
#[test]
fn computer_takeover_shows_in_local_rooms_and_where_the_lobby_takes_it() {
    let control = COMPUTER_TAKEOVER;
    for (room, help) in [
        (SetupFlavor::Lan, "VERA:ComputerTakeoverHelp"),
        (SetupFlavor::Wol, "VERA:ComputerTakeoverOnlineHelp"),
    ] {
        room_checkbox_shows_help_and_only_the_host_can_toggle_it_in(&[room], control, help);
    }
    let mut view = vera_room_view();
    assert!(on_game_options_page(&view, RoomBox::MoreOptions, control));
    view.offers_takeover = false;
    assert!(!view.enabled(control));
    assert!(!on_game_options_page(&view, RoomBox::MoreOptions, control));
}

/// No two boxes of the room's Game Options share a control or a place.
#[test]
fn room_checkboxes_have_their_own_ids_and_places() {
    let layout = MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Lan, true), 800, 600, false);
    for (index, a) in layout.room_checkboxes.iter().enumerate() {
        for (other, b) in layout.room_checkboxes.iter().enumerate().skip(index + 1) {
            assert_ne!(ROOM_CHECKBOXES[index], ROOM_CHECKBOXES[other]);
            assert_ne!((a.x, a.y), (b.x, b.y), "{index} and {other}");
        }
    }
}

fn room_checkbox_shows_help_and_only_the_host_can_toggle_it(control: u16, help: &str) {
    let rooms = [SetupFlavor::Lan, SetupFlavor::Wol];
    room_checkbox_shows_help_and_only_the_host_can_toggle_it_in(&rooms, control, help);
}

fn room_checkbox_shows_help_and_only_the_host_can_toggle_it_in(
    rooms: &[SetupFlavor],
    control: u16,
    help: &str,
) {
    let index = ROOM_CHECKBOXES
        .iter()
        .position(|&id| id == control)
        .unwrap();
    for &flavor in rooms {
        let mut view = vera_room_view();
        let page = RoomBox::MoreOptions;
        let toggle = |view: &SetupView, on| action(view, page, PageEvent::Toggled(control, on));
        let mut ui = MultiplayerSetupState::default();
        ui.show_game_options(Some(RoomBox::MoreOptions));
        for enabled in [false, true] {
            view.room_checks[index] = enabled;
            view.dialog = dialog(true, flavor, true);
            assert!(view.enabled(control));
            assert_eq!(tooltip_key(view.dialog, control).as_deref(), Some(help));
            assert_eq!(
                toggle(&view, !enabled),
                Some(SetupAction::Toggle { control })
            );
            view.locked = true;
            assert!(!view.enabled(control));
            view.locked = false;
            view.dialog = dialog(false, flavor, true);
            assert!(!view.enabled(control));
            assert_eq!(tooltip_key(view.dialog, control).as_deref(), Some(help));
            let layout = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
            let controller = widgets(&ui, &view, &layout);
            let root = controller.root_in(GAME_OPTIONS_BOX).unwrap();
            let gui = controller.gui();
            let node = gui.find_id(root, i32::from(control)).unwrap();
            assert_eq!(
                gui.get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(true))
            );
            assert_eq!(
                gui.get(node, Prop::Enabled).unwrap(),
                Some(&Value::Bool(false))
            );
            assert_eq!(
                gui.get(node, Prop::Checked).unwrap(),
                Some(&Value::Bool(enabled))
            );
        }
    }
}

#[test]
fn allow_automation_checkbox_is_hidden_from_room_game_options() {
    assert!(
        ROOM_CHECKBOX_LABELS
            .iter()
            .all(|&label| label != "VERA:AllowAutomation")
    );
}

/// The open popup takes every press, over the room's rows too; closed,
/// VERA's room has no options of its own, while the native room keeps
/// them in place.
#[test]
fn game_options_popup_holds_the_room_options() {
    let popup_layout =
        MultiplayerSetupLayout::new(dialog(true, SetupFlavor::Wol, true), 800, 600, false);
    let popup = popup_layout.game_options.unwrap();
    // The checkboxes may cover the art; the trackbars and OK stay right
    // of it, and no page's controls overlap each other or its buttons.
    let overlap = |a: RectPx, b: RectPx| {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    };
    for page in [RoomBox::GameOptions, RoomBox::MoreOptions] {
        let rects: Vec<(u16, RectPx)> = game_options_controls(page)
            .into_iter()
            .chain([GAME_OPTIONS_PAGE, GAME_OPTIONS_OK])
            .map(|id| (id, popup_layout.control_rect(id).unwrap()))
            .collect();
        for (index, &(id, rect)) in rects.iter().enumerate() {
            let bar = OPTION_TRACKBARS.contains(&id)
                || matches!(id, TECH_LEVEL | SUPERWEAPON_LIMIT | GAME_OPTIONS_OK);
            let left = if bar { 215 } else { 0 };
            assert!(
                rect.x >= popup.dialog.x + left
                    && rect.x + rect.w <= popup.dialog.x + popup.dialog.w
                    && rect.y + rect.h <= popup.dialog.y + popup.dialog.h,
                "{id:#x} at {rect:?}"
            );
            for &(other, beside) in &rects[index + 1..] {
                assert!(!overlap(rect, beside), "{id:#x} overlaps {other:#x}");
            }
        }
    }
    let mut view = vera_room_view();
    let mut ui = MultiplayerSetupState {
        game_options: true,
        ..MultiplayerSetupState::default()
    };
    let mut controller = widgets(&ui, &view, &popup_layout);
    let center = |rect: RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
    assert_eq!(
        hit(&controller, center(popup_layout.checkboxes[0]), false),
        Some(CHECKBOXES[0])
    );
    assert_eq!(hit(&controller, center(popup_layout.chat), false), None);
    // Each page takes presses on its own options only.
    let more = center(popup_layout.room_checkboxes[0]);
    assert_eq!(hit(&controller, more, false), None);
    ui.show_game_options(Some(RoomBox::MoreOptions));
    sync(&mut controller, &ui, &view, &popup_layout, true);
    assert_eq!(hit(&controller, more, false), Some(ROOM_CHECKBOXES[0]));
    assert_ne!(
        hit(&controller, center(popup_layout.checkboxes[0]), false),
        Some(CHECKBOXES[0])
    );
    // The team bar under the roster holds the Teams count, and the
    // host's Room size, Quick Team Setup and Bulk Seat Actions; a guest
    // has neither list.
    ui.show_game_options(None);
    for id in [TEAM_MENU, SEAT_MENU] {
        view.combos.push(SetupCombo {
            id,
            row: u8::MAX,
            enabled: true,
            visible: true,
            selected: Some(0),
            choices: Vec::new(),
            list_w: 0,
        });
    }
    for (id, range) in [
        (TEAM_COUNT, TrackbarRange::new(1, 15, 1)),
        (ROOM_SIZE, TrackbarRange::new(2, 30, 1)),
    ] {
        view.trackbars.push(SetupTrackbar {
            id,
            value: 2,
            range,
            enabled: true,
            visible: true,
        });
    }
    let bar = popup_layout.team_bar.unwrap();
    let roster = popup_layout.roster_area;
    let chat_log = popup_layout.chat_log;
    assert!(
        bar.x == roster.x
            && roster.y + roster.h < bar.y
            && bar.x + bar.w < chat_log.x
            && chat_log.y + chat_log.h <= popup_layout.chat.y
    );
    for id in [TEAM_COUNT, ROOM_SIZE, TEAM_MENU, SEAT_MENU] {
        let rect = popup_layout.control_rect(id).unwrap();
        assert!(
            rect.x >= bar.x
                && rect.x + rect.w <= bar.x + bar.w
                && rect.y >= bar.y
                && rect.y + rect.h <= bar.y + bar.h,
            "{id:#x} at {rect:?}"
        );
        sync(&mut controller, &ui, &view, &popup_layout, true);
        assert_eq!(hit(&controller, center(rect), false), Some(id));
    }
    // At 800x600 Room size stacks under the Teams count, the two
    // trackbars in one column, and the lists stand side by side.
    let [teams, room, team_menu, seat_menu] = [TEAM_COUNT, ROOM_SIZE, TEAM_MENU, SEAT_MENU]
        .map(|id| popup_layout.control_rect(id).unwrap());
    assert!(teams.y < room.y && teams.x == room.x);
    // Their windows are half again as wide as the room's, with a frame.
    let small = popup_layout.control_scale(TEAM_COUNT);
    let base = small.base_rect(teams);
    assert!(
        base.w == TEAM_BAR_TRACKBAR_WINDOW.0
            && crate::ui::shell::trackbar_frames::drawn_trackbar_frame_slot(
                true, base.w, base.h, small
            )
            .is_some()
    );
    assert!(team_menu.y == seat_menu.y && team_menu.x + team_menu.w < seat_menu.x);
    // Its art draws at 78% of the shell's size.
    assert_eq!(popup_layout.control_scale(TEAM_COUNT).factor(), 0.78);
    assert_eq!(popup_layout.control_scale(SPEED).factor(), 1.0);
    let mut guest =
        MultiplayerSetupLayout::new(dialog(false, SetupFlavor::Wol, true), 800, 600, false);
    assert_eq!(guest.control_rect(TEAM_MENU), None);
    assert_eq!(guest.control_rect(SEAT_MENU), None);
    // Without teams the host's bar keeps only Room size, on one line;
    // a guest's roster reaches the chat panel's reserved top edge.
    let mut no_teams = popup_layout.clone();
    no_teams.fit_team_bar(dialog(true, SetupFlavor::Wol, true), false, true);
    let room = no_teams.control_rect(ROOM_SIZE).unwrap();
    assert!(room.w > 0 && no_teams.team_bar.unwrap().y < room.y);
    let no_teams_bar = no_teams.team_bar.unwrap();
    assert!(
        room.x >= no_teams_bar.x && room.x + room.w <= no_teams_bar.x + no_teams_bar.w,
        "Room size {room:?} escapes team bar {no_teams_bar:?}"
    );
    assert!(room.y >= no_teams_bar.y && room.y + room.h <= no_teams_bar.y + no_teams_bar.h);
    let room_base = small.base_rect(room);
    let room_frame = small.scale_rect(RectPx::new(
        room_base.x - 2,
        room_base.y - 2,
        TEAM_BAR_TRACKBAR_WINDOW.0,
        TEAM_BAR_TRACKBAR_WINDOW.1,
    ));
    assert!(
        room_frame.x >= no_teams_bar.x
            && room_frame.x + room_frame.w <= no_teams_bar.x + no_teams_bar.w
            && room_frame.y >= no_teams_bar.y
            && room_frame.y + room_frame.h <= no_teams_bar.y + no_teams_bar.h,
        "Room size frame {room_frame:?} escapes team bar {no_teams_bar:?}"
    );
    assert_eq!(no_teams.control_rect(TEAM_COUNT).unwrap().w, 0);
    assert_eq!(no_teams.control_rect(TEAM_MENU), None);
    assert!(no_teams.control_rect(SEAT_MENU).is_some());
    // The host's box rises to the chat log's top either way.
    assert!(no_teams.team_bar.unwrap().h <= popup_layout.team_bar.unwrap().h);
    guest.fit_team_bar(dialog(false, SetupFlavor::Wol, true), false, false);
    assert_eq!(guest.team_bar, None);
    assert_eq!(
        guest.roster_bottom,
        guest.roster_limit.min(guest.roster_clip_bottom)
    );
    // VERA's missing-map offer takes every press until it is answered.
    ui.map_offer = Some(MapOffer {
        name: String::new(),
        message: String::new(),
        button_key: "VERA:Download",
        downloading: false,
        opened: Instant::now(),
    });
    sync(&mut controller, &ui, &view, &popup_layout, true);
    assert_eq!(hit(&controller, center(popup_layout.chat), false), None);
    assert_eq!(
        hit(&controller, center(popup_layout.map_offer.button(0)), false),
        Some(MAP_OFFER_DOWNLOAD)
    );
    ui.map_offer = None;
    sync(&mut controller, &ui, &view, &popup_layout, true);
    assert_ne!(
        hit(&controller, center(popup_layout.checkboxes[0]), false),
        Some(CHECKBOXES[0])
    );
    view.dialog = dialog(true, SetupFlavor::Wol, false);
    let native = MultiplayerSetupLayout::new(view.dialog, 800, 600, false);
    assert!(native.game_options.is_none());
    let controller = widgets(&ui, &view, &native);
    assert_eq!(
        hit(&controller, center(native.checkboxes[0]), false),
        Some(CHECKBOXES[0])
    );
}

#[test]
fn setup_controls_follow_original_resources_and_executed_relayout() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_lobby.json",
    ))
    .unwrap();
    for case in corpus["setup_layouts"].as_array().unwrap() {
        // BC6 shares the fixture; ui::coop_score_shell owns its layout.
        if case["dialog"] == 0xBC6 {
            continue;
        }
        let dialog = SetupDialog {
            host: case["dialog"] == 0xBC,
            flavor: SetupFlavor::Lan,
            modern: false,
        };
        let layout = MultiplayerSetupLayout::new(
            dialog,
            case["width"].as_i64().unwrap() as i32,
            case["height"].as_i64().unwrap() as i32,
            false,
        );
        for child in case["children"].as_array().unwrap() {
            let id = child["id"].as_u64().unwrap() as u16;
            let Some(actual) = layout.control_rect(id) else {
                continue;
            };
            // Co-op controls are repositioned by their active mode later;
            // this corpus is the common resource relayout only.
            if id == DIFFICULTY {
                continue;
            }
            let a = child["rect"].as_array().unwrap();
            let mut native = RectPx::new(
                a[0].as_i64().unwrap() as i32,
                a[1].as_i64().unwrap() as i32,
                a[2].as_i64().unwrap() as i32,
                a[3].as_i64().unwrap() as i32,
            );
            if SetupColumn::decode(id).is_some() {
                native.h = 24;
            }
            if id == CHAT {
                native = RectPx::new(native.x + 1, native.y + 1, native.w - 2, native.h - 2);
            }
            assert_eq!(actual, native, "dialog{} control{id:#x}", case["dialog"]);
        }
    }
}

#[test]
fn setup_help_uses_original_host_and_guest_control_tables() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_lobby.json",
    ))
    .unwrap();
    for case in corpus["setup_help"].as_array().unwrap() {
        if case["dialog"] == 0xBC6 {
            continue;
        }
        assert_eq!(
            tooltip_key(
                SetupDialog {
                    host: case["dialog"] == 0xBC,
                    flavor: SetupFlavor::Lan,
                    modern: false,
                },
                case["control"].as_u64().unwrap() as u16
            )
            .as_deref(),
            case["key"].as_str(),
            "{case}"
        );
    }
}

/// C2/C9 executed relayout and help tables
/// (`tools/storage_oracle/wol_shell.json`).
#[test]
fn wol_setup_controls_and_help_follow_the_executed_c2_c9_tables() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/wol_shell.json",
    ))
    .unwrap();
    let parse_id = |key: &str| u16::from_str_radix(key.trim_start_matches("0x"), 16).ok();
    for (key, host) in [("0xC2", true), ("0xC9", false)] {
        let dialog = SetupDialog {
            host,
            flavor: SetupFlavor::Wol,
            modern: false,
        };
        let mut checked = 0;
        for (size, case) in corpus["layouts"][key]["sizes"].as_object().unwrap() {
            let (width, height) = size.split_once('x').unwrap();
            let layout = MultiplayerSetupLayout::new(
                dialog,
                width.parse().unwrap(),
                height.parse().unwrap(),
                false,
            );
            for (id, child) in case["controls"].as_object().unwrap() {
                let Some(id) = parse_id(id) else {
                    continue;
                };
                let Some(actual) = layout.control_rect(id) else {
                    continue;
                };
                if id == DIFFICULTY {
                    continue;
                }
                let a = child["rect"].as_array().unwrap();
                let mut native = RectPx::new(
                    a[0].as_i64().unwrap() as i32,
                    a[1].as_i64().unwrap() as i32,
                    a[2].as_i64().unwrap() as i32,
                    a[3].as_i64().unwrap() as i32,
                );
                if SetupColumn::decode(id).is_some() {
                    native.h = 24;
                }
                if id == CHAT {
                    native =
                        RectPx::new(native.x + 1, native.y + 1, native.w - 2, native.h - 2);
                }
                assert_eq!(actual, native, "{key} {size} control {id:#x}");
                checked += 1;
            }
        }
        assert!(checked > 100, "{key}: {checked} controls compared");
        for (id, help) in corpus["help"][key].as_object().unwrap() {
            let Some(id) = parse_id(id) else {
                continue;
            };
            assert_eq!(
                tooltip_key(dialog, id).as_deref(),
                help.as_str(),
                "{key} control {id:#x}"
            );
        }
    }
}

#[test]
fn setup_retains_native_row_identity_across_columns() {
    for row in 0..8 {
        for column in SetupColumn::ALL {
            assert_eq!(
                SetupColumn::decode(column.control(row)),
                Some((column, row))
            );
        }
    }
    assert_eq!(SetupColumn::decode(0x6A9), None);
}


#[test]
fn lobby_automation_ui_controls_are_separate_from_ready_and_nonoverlapping() {
    if !cfg!(any(target_os="windows",target_os="linux",target_os="macos")) {return;}
    for (host,(w,h)) in [true,false].into_iter()
        .flat_map(|host|[(800,600),(1024,768),(1280,720),(1920,1080)].map(|size|(host,size))) {
        let mut view=vera_room_view();
        view.dialog=dialog(host,SetupFlavor::Lan,true);
        let layout=MultiplayerSetupLayout::new(view.dialog,w,h,true);
        let mut opening=layout.clone();
        assert!(!opening.chat_log_expanded());
        opening.chat_log.y-=1;
        opening.chat_log.h+=1;
        assert!(opening.chat_log_expanded(),"the drawer covers the roster from its first pixel");
        let input=layout.chat_text(view.dialog);
        let review=layout.lan_ai_rect(view.dialog,LAN_AI_REVIEW).expect("shown at every size");
        let mut previous=if review.y==input.y {input.x+input.w} else {layout.chat_log.x};
        for id in LAN_AI_CONTROLS {
            if id==LAN_AI_FILE && !host {
                assert!(layout.lan_ai_rect(view.dialog,id).is_none());
                assert!(!view.enabled(id));
                continue;
            }
            let rect=layout.lan_ai_rect(view.dialog,id).expect("desktop modern LAN AI control");
            assert!(rect.x>=previous && rect.w>0);
            previous=rect.x+rect.w;
            assert!(view.enabled(id));
            assert!(matches!(action(&view,RoomBox::GameOptions,PageEvent::Activated(id)),
                Some(SetupAction::LanAutomation(found)) if found==id));
        }
        view.locked=true;
        assert!(!view.enabled(LAN_AI_ACCEPT));
        view.locked=false;
        view.dialog=dialog(host,SetupFlavor::Wol,true);
        assert!(!view.enabled(LAN_AI_ACCEPT));
        assert!(layout.lan_ai_rect(view.dialog,LAN_AI_REVIEW).is_none());
    }
}
