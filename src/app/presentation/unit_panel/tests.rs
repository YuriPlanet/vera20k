//! Shared drawer behavior, including steering the selected antenna group.
use super::super::radar_coverage::steering::Tracker;
use super::*;

#[derive(Default)]
struct Console {
    panel: UnitPanel,
    radio: RadarCoverage,
}

impl Console {
    fn resolve(&mut self, order: &[u64]) {
        self.radio.controls.resolve(order, &mut self.radio.arrays);
        let ids = self.radio.controls.selection.clone();
        self.panel.change_selection(Selection {
            ids,
            ..Default::default()
        });
        self.panel.radio = self.radio.controls.current.is_some();
    }

    fn control_button(&mut self, at: (f32, f32), button: usize, pressed: bool) -> bool {
        self.panel
            .control_button(at, button, pressed, &mut self.radio)
    }
    fn control_motion(&mut self, at: (f32, f32)) -> bool {
        self.panel.control_motion(at, &mut self.radio)
    }
    fn take_dismiss(&mut self) -> bool {
        self.panel.take_action() == Some(Action::Dismiss)
    }
}

fn panel(scale: u32) -> Console {
    let mut view = Console::default();
    let owner = crate::sim::intern::StringInterner::new().intern("Americans");
    for (id, facing) in [(7, 0), (9, 16384), (12, 32768)] {
        view.radio
            .arrays
            .insert(id, Tracker::new(owner, facing, 0, 120));
    }
    view.radio.controls.selection = vec![9, 7];
    view.resolve(&[]);
    view.panel.placement.commands_end = Some(340. * scale as f32 / 100.);
    view.panel.layout = view
        .panel
        .placement
        .layout(SidebarFrame::new(1280, 800, scale));
    update(&mut view, 0, true);
    view
}

fn update(view: &mut Console, frame: u32, second_online: bool) {
    view.radio.update_panel_fixture(frame, second_online);
}

fn press(view: &mut Console, x: f32, y: f32) {
    let l = view.panel.layout.unwrap();
    let p = (l.area.x + l.scale * x, l.area.y + l.scale * y);
    assert!(view.control_button(p, 0, true));
    assert!(view.panel.button_captured(false));
    assert!(view.control_button(p, 0, false));
    assert!(!view.panel.button_captured(false));
    assert!(!view.control_button(p, 0, false));
}

fn aim_up(view: &mut Console) {
    let l = view.panel.layout.unwrap();
    let start = center(l, l.action_rect(3));
    let end = (start.0, start.1 - 60. * l.scale);
    assert!(view.control_button(start, 0, true));
    assert!(view.control_motion(end));
    assert!(view.control_button(end, 0, false));
}

fn key(view: &mut Console, i: usize) {
    let r = view.panel.layout.unwrap().action_rect(i);
    press(view, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

#[test]
fn hold_ignores_click_jitter_and_aims_from_the_press_in_both_layouts() {
    for scale in [100, 150, 200] {
        let mut v = panel(scale);
        for floating in [false, true] {
            let l = v.panel.layout.unwrap();
            if floating {
                click(&mut v, center(l, l.toggle_rect()));
            }
            let l = v.panel.layout.unwrap();
            assert_eq!(l.expanded, floating);
            key(&mut v, 1);
            let start = center(l, l.action_rect(3));
            let start = (start.0 - 10. * l.scale, start.1);
            let bearing = v.radio.arrays[&7].bearing;
            assert!(v.control_button(start, 0, true));
            assert!(v.panel.control_grabbed());
            let near = (start.0 + 4. * l.scale, start.1 + 3. * l.scale);
            assert!(v.control_motion(near));
            assert!(!v.panel.control_dragging());
            assert!(v.control_button(near, 0, false));
            assert!(!v.panel.control_grabbed());
            for id in [7, 9] {
                assert_eq!(v.radio.arrays[&id].steering_order(), Order::Point(bearing));
            }

            // A release may arrive at a different position than the last move.
            let far = (start.0 - l.area.w, start.1);
            assert!(v.control_button(start, 0, true));
            assert!(v.control_motion(far));
            assert!(v.panel.control_dragging() && v.panel.over_controls(far.0, far.1));
            assert_eq!(
                v.radio.arrays[&7].steering_order(),
                Order::Point(direction([-1., 1.]))
            );
            let end = (far.0, start.1 - l.area.w);
            assert!(v.control_button(end, 0, false));
            assert!(!v.panel.control_grabbed() && !v.panel.button_captured(false));
            assert!(!v.panel.over_controls(end.0, end.1));
            for id in [7, 9] {
                assert_eq!(
                    v.radio.arrays[&id].steering_order(),
                    Order::Point(direction([-3., -1.]))
                );
            }
            assert_eq!(v.radio.arrays[&12].mode, Mode::Auto);
            assert_eq!(v.panel.layout.unwrap().area, l.area);
        }
    }
}

#[test]
fn switching_trucks_cancels_aim_but_consumes_the_release() {
    let mut v = panel(100);
    let l = v.panel.layout.unwrap();
    let hold = center(l, l.action_rect(3));
    assert!(v.control_button(hold, 0, true));
    assert!(v.control_motion((hold.0 - 24., hold.1)));
    assert!(v.panel.control_dragging());
    v.radio.controls.selection = vec![12];
    v.resolve(&[12]);
    assert!(!v.panel.control_grabbed() && v.panel.button_captured(false));
    assert!(!v.control_motion((hold.0, hold.1 - 40.)));
    assert!(v.control_button((hold.0, hold.1 - 40.), 0, false));
    assert!(!v.panel.button_captured(false));
    assert_eq!(v.radio.arrays[&12].mode, Mode::Auto);
}

#[test]
fn compact_controls_use_the_full_width_and_the_gaps_ignore_clicks() {
    let mut v = panel(100);
    let dock = v.panel.layout.unwrap();
    assert_eq!((dock.width(), dock.height()), (384., 116.));
    click(&mut v, center(dock, dock.toggle_rect()));
    let window = v.panel.layout.unwrap();
    assert_eq!((window.width(), window.height()), (404., 164.));
    for l in [dock, window] {
        let first = l.action_rect(0);
        let last = l.action_rect(3);
        assert!(
            first.x == l.keys_left()
                && first.x >= l.inset() + 68.
                && last.x + last.w >= l.width() - 15.
        );
        let gap = (
            l.area.x + first.x * l.scale,
            l.area.y + (first.y + first.h + 1.) * l.scale,
        );
        assert!(l.hit(gap, true) == Some(Hit::Case));
        check_buttons(l);
    }
}

#[test]
fn group_controls_apply_to_selected_tracks_only_and_survive_reselection() {
    for scale in [100, 150] {
        let mut v = panel(scale);
        key(&mut v, 1);
        assert_eq!(v.radio.arrays[&7].mode, Mode::Spin);
        assert_eq!(v.radio.arrays[&9].mode, Mode::Spin);
        key(&mut v, 2);
        update(&mut v, 66, true);
        for id in [7, 9] {
            assert_eq!(v.radio.arrays[&id].mode, Mode::AirTrack);
            assert!(v.radio.arrays[&id].scanning());
        }
        aim_up(&mut v);
        update(&mut v, 140, true);
        let forward = direction([-1., -1.]);
        for id in [7, 9] {
            v.radio.controls.selection = vec![id];
            v.resolve(&[]);
            assert_eq!(v.radio.arrays[&id].mode, Mode::Hold);
            assert_eq!(v.radio.arrays[&id].bearing, forward);
        }
        assert_eq!(v.radio.arrays[&12].mode, Mode::Auto);
        key(&mut v, 0);
        assert_eq!(v.radio.arrays[&9].mode, Mode::Auto);
        assert_eq!(v.radio.arrays[&7].mode, Mode::Hold);
    }
}

#[test]
fn selection_copies_the_first_trucks_command_and_width_in_both_orders() {
    for (first, second) in [(9, 7), (7, 9)] {
        let mut v = panel(100);
        v.radio.controls.selection = vec![first];
        v.resolve(&[first]);
        key(&mut v, 2);
        key(&mut v, 5);
        key(&mut v, 5);
        assert_eq!(v.radio.arrays[&second].mode, Mode::Auto);
        assert_eq!(v.radio.arrays[&second].width, None);
        // Delivery can follow screen depth or stable ID. Only the input
        // ledger decides which of two simultaneously picked trucks leads.
        v.radio.controls.selection = vec![second, first];
        v.radio.controls.current = None;
        v.resolve(&[99, first, second]);
        assert_eq!(v.radio.controls.current, Some(first));
        assert_eq!(v.radio.arrays[&second].mode, Mode::AirTrack);
        assert_eq!(v.radio.arrays[&second].width, Some(90));
        assert_eq!(v.radio.arrays[&12].mode, Mode::Auto);
        for width in [Some(60), None, Some(120), Some(90)] {
            key(&mut v, 5);
            assert_eq!(v.radio.arrays[&first].width, width);
            assert_eq!(v.radio.arrays[&second].width, width);
        }
        let locked = v.radio.arrays[&first].bearing;
        key(&mut v, 3);
        update(&mut v, 64, true);
        assert_eq!(v.radio.arrays[&second].bearing, locked);
        key(&mut v, 4);
        assert!(v.radio.arrays[&7].scanning() && v.radio.arrays[&9].scanning());
        assert!(!v.radio.arrays[&12].scanning());
        for frame in 65..=320 {
            v.resolve(&[first, second]);
            update(&mut v, frame, true);
        }
        assert!(!v.radio.arrays[&7].scanning() && !v.radio.arrays[&9].scanning());
        assert_eq!(v.radio.arrays[&second].bearing, locked);
    }
}

#[test]
fn joining_a_hold_copies_its_target_even_if_the_leader_is_still_turning() {
    let mut v = panel(100);
    v.radio.controls.selection = vec![9];
    v.resolve(&[9]);
    aim_up(&mut v);
    let goal = direction([-1., -1.]);
    assert_ne!(v.radio.arrays[&9].bearing, goal);
    v.radio.controls.selection = vec![7, 9];
    v.resolve(&[]);
    assert_eq!(v.radio.controls.current, Some(9));
    for id in [7, 9] {
        assert_eq!(v.radio.arrays[&id].steering_order(), Order::Point(goal));
    }
    update(&mut v, 72, true);
    assert_eq!(v.radio.arrays[&7].bearing, goal);
    assert_eq!(v.radio.arrays[&9].bearing, goal);
}

#[test]
fn joining_an_automatic_scan_copies_settings_but_not_scan_progress() {
    let mut v = panel(100);
    v.radio.controls.selection = vec![7];
    v.resolve(&[7]);
    key(&mut v, 4);
    v.radio
        .arrays
        .get_mut(&9)
        .unwrap()
        .order(Order::Mode(Mode::Spin));
    v.radio.controls.selection = vec![7, 9];
    v.resolve(&[7, 9]);
    assert!(v.radio.arrays[&7].scanning());
    assert_eq!(v.radio.arrays[&9].mode, Mode::Auto);
    assert!(!v.radio.arrays[&9].scanning());
}

#[test]
fn power_loss_does_not_discard_shared_settings_or_start_a_phantom_scan() {
    let mut v = panel(100);
    update(&mut v, 10, false);
    assert_eq!(v.radio.readout(false).unwrap().group.online, 1);
    key(&mut v, 3);
    key(&mut v, 5);
    key(&mut v, 4);
    assert!(v.radio.arrays[&7].scanning());
    assert!(!v.radio.arrays[&9].scanning());
    update(&mut v, 90, true);
    assert!(v.radio.arrays[&9].linked());
    assert_eq!(v.radio.arrays[&9].width, Some(120));
    assert_eq!(v.radio.arrays[&9].mode, Mode::Hold);
    assert!(!v.radio.arrays[&9].scanning());
}

#[test]
fn pin_outlives_selection_and_releases_outside_do_not_leak() {
    let mut v = panel(100);
    let l = v.panel.layout.unwrap();
    let p = center(l, l.pin_rect());
    assert!(!v.control_button((1., 1.), 0, true));
    assert!(!v.control_button(p, 0, false));
    assert!(v.control_button(p, 1, true));
    assert!(v.control_button((1., 1.), 1, false));
    assert!(!v.radio.controls.pinned);
    click(&mut v, p);
    v.radio.controls.selection.clear();
    v.resolve(&[]);
    v.panel.layout = None;
    assert_eq!(v.radio.moment().network_strength, 1.);
    assert!(!v.panel.over_controls(p.0, p.1));
    v.radio.reset();
    assert_eq!(v.radio.moment().network_strength, 0.);
}

#[test]
fn bank_drawer_reserves_the_command_keys_at_each_sidebar_scale() {
    for (w, h, scale) in [
        (1024, 768, 100),
        (1280, 800, 150),
        (1920, 1080, 200),
        (1600, 900, 200),
    ] {
        let frame = SidebarFrame::new(w, h, scale);
        let v = panel(scale);
        let l = v.panel.placement.layout(frame).unwrap();
        let cap = l.cap().unwrap();
        let (x, y, width, height) = frame.strip();
        assert!(l.docked && !l.expanded);
        assert_eq!(l.area.x + l.area.w, (x + width) as f32);
        assert_eq!(l.area.y + l.area.h, (y + height) as f32);
        assert_eq!(cap.x + cap.w, l.area.x);
        assert!(cap.x >= x as f32 + 340. * frame.scale());
        assert_eq!(cap.y, y as f32);
        assert_eq!(cap.h, height as f32);
        check_buttons(l);
    }
    for (w, h, scale) in [
        (800, 600, 100),
        (800, 600, 150),
        (1024, 768, 200),
        (1280, 800, 200),
        (640, 480, 100),
    ] {
        let frame = SidebarFrame::new(w, h, scale);
        let l = panel(scale).panel.placement.layout(frame).unwrap();
        assert!(l.cap().is_none() && !l.docked);
        assert!(l.area.y + l.area.h < frame.strip().1 as f32);
        check_buttons(l);
    }
}

#[test]
fn an_extended_button_list_and_collapsed_thumb_stay_clickable() {
    use crate::ui::sidebar::command_bar::CommandBarLayout;
    let mut view = panel(100);
    for (width, height, scale) in [
        (1024, 768, 100),
        (1440, 960, 150),
        (1920, 1080, 200),
        (1600, 900, 100),
    ] {
        let frame = SidebarFrame::new(width, height, scale);
        let (w, h) = frame.layout_size();
        for open in [true, false] {
            let bar = CommandBarLayout::new(
                [w, h],
                w - frame.bar_surface_size().0,
                [28, 32],
                [52, 32],
                [28, 32],
                open,
            )
            .unwrap()
            .flush_left();
            let mut slots: Vec<_> = (0..11).map(Some).collect();
            slots[5] = None;
            view.panel.reserve_strip(frame, Some(&(bar, slots)));
            let layout = view.panel.place(frame).unwrap();
            assert!(layout.scale >= 1. && layout.width() >= docking::MIN_DOCK_WIDTH - 1.);
            if width == 1024 {
                assert!(!layout.docked);
            }
            if width == 1600 {
                assert_eq!(layout.docked, open);
            }
            let last = if open {
                bar.slot(10).unwrap()
            } else {
                bar.left_cap
            };
            let [x, y, w, h] = frame.bar_rect_to_frame_px(last);
            assert!(
                !view
                    .panel
                    .over_controls((x + w / 2) as f32, (y + h / 2) as f32)
            );
            if let Some(cap) = layout.cap() {
                assert!(open && cap.x >= (x + w) as f32);
            } else {
                assert!(layout.area.y + layout.area.h <= frame.strip().1 as f32);
            }
            check_buttons(layout);
        }
    }
}

#[test]
fn open_drawers_and_factory_controls_temporarily_displace_the_panel() {
    for (w, h, obstruction) in [
        (
            1024,
            768,
            Rect {
                x: 408.,
                y: 608.,
                w: 448.,
                h: 160.,
            },
        ),
        (
            640,
            480,
            Rect {
                x: 5.,
                y: 418.,
                w: 281.,
                h: 26.,
            },
        ),
        (
            1280,
            800,
            Rect {
                x: 340.,
                y: 768.,
                w: 744.,
                h: 32.,
            },
        ),
    ] {
        let frame = SidebarFrame::new(w, h, 100);
        let mut view = panel(100);
        let initial = view.panel.place(frame).unwrap();
        view.panel.reserve_panels(std::iter::once(obstruction));
        let raised = view.panel.place(frame).unwrap();
        assert!(!raised.docked && raised.area.y + raised.area.h <= obstruction.y);
        assert!(
            !view
                .panel
                .over_controls(obstruction.x + obstruction.w - 10., obstruction.y + 11.)
        );
        check_buttons(raised);
        if w == 640 {
            assert!(!view.control_button((259., 429.), 0, true));
            assert!(!view.control_button((259., 429.), 0, false));
        }
        view.panel.reserve_panels(std::iter::empty());
        let restored = view.panel.place(frame).unwrap();
        assert_eq!(restored.area, initial.area);
        assert_eq!(restored.docked, initial.docked);
    }
}

#[test]
fn a_floating_drawer_returns_to_the_players_position_when_an_obstacle_closes() {
    let mut view = panel(100);
    let first = view.panel.layout.unwrap();
    let frame = first.frame;
    click(&mut view, center(first, first.toggle_rect()));
    let window = view.panel.place(frame).unwrap();
    let key = center(window, window.close_rect());
    assert!(view.control_button(key, 0, true));
    view.panel.reserve_panels(std::iter::once(window.area));
    let shifted = view.panel.place(frame).unwrap();
    assert!(shifted.expanded && shifted.area.y + shifted.area.h <= window.area.y);
    view.panel.reserve_panels(std::iter::empty());
    assert_eq!(view.panel.place(frame).unwrap().area, window.area);
    assert!(view.control_button(key, 0, false));
    assert_eq!(view.panel.take_action(), None);
    click(&mut view, key);
    assert!(view.take_dismiss());
}

fn center(l: Layout, r: Rect) -> (f32, f32) {
    (
        l.area.x + (r.x + r.w * 0.5) * l.scale,
        l.area.y + (r.y + r.h * 0.5) * l.scale,
    )
}

fn check_buttons(l: Layout) {
    assert!(l.toggle_rect().x + l.toggle_rect().w < l.close_rect().x);
    for (button, hit) in [(l.toggle_rect(), Hit::Toggle), (l.close_rect(), Hit::Close)] {
        assert_eq!(button.y, l.grip_y());
        assert!(button.y + button.h <= l.content_y());
        assert_eq!(l.hit(center(l, button), false), Some(hit));
    }
    let scan = l.action_rect(4);
    let pin = l.pin_rect();
    assert_eq!(scan.y, pin.y);
    assert!((scan.w - pin.w).abs() <= 1.);
    assert!(scan.x + scan.w < pin.x && pin.x + pin.w <= l.width() - l.inset() - 43.);
    for (i, action) in KEYS.into_iter().enumerate() {
        let r = l.action_rect(i);
        assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= l.width() && r.y + r.h <= l.height());
        assert!(l.hit(center(l, r), true) == Some(action), "action {i}");
    }
    for (r, action) in [
        (l.toggle_rect(), Hit::Toggle),
        (l.close_rect(), Hit::Close),
        (l.pin_rect(), Hit::Radar(Key::Pin)),
    ] {
        assert!(l.hit(center(l, r), true) == Some(action));
    }
    let (x, y) = grip(l);
    assert!(l.hit((x, y), true) == Some(Hit::Grip));
}

fn grip(l: Layout) -> (f32, f32) {
    (
        l.area.x + l.area.w * 0.5,
        l.area.y + (l.grip_y() + 10.) * l.scale,
    )
}

fn click(v: &mut Console, p: (f32, f32)) {
    assert!(v.control_button(p, 0, true));
    assert!(v.control_button(p, 0, false));
    assert!(!v.panel.button_captured(false));
}

#[test]
fn grip_moves_above_strip_then_pulls_free_and_redocks_without_a_map_band() {
    for scale in [100, 150] {
        let mut v = panel(scale);
        let initial = v.panel.layout.unwrap();
        let from = grip(initial);
        assert!(v.control_button(from, 0, true));
        assert!(v.panel.control_grabbed());
        v.control_motion((from.0 + 1., from.1 + 1.));
        assert!(!v.panel.control_dragging());
        let above = (from.0 - 100., from.1 - initial.frame.strip().3 as f32 - 7.);
        assert!(v.control_motion(above) && v.panel.control_dragging());
        assert!(v.control_button(above, 0, false));
        let up = v.panel.layout.unwrap();
        assert!(!up.expanded && !up.docked && up.area.x < initial.area.x);
        assert!(!v.radio.controls.pinned);
        let p = grip(up);
        assert!(v.control_button(p, 0, true));
        assert!(v.control_motion((300., 175.)));
        assert!(v.panel.layout.unwrap().expanded);
        v.panel.cancel_control_gesture();
        assert!(!v.panel.layout.unwrap().expanded && !v.panel.control_grabbed());
        assert!(v.control_button(p, 0, true));
        assert!(v.control_button((350., 175.), 0, false));
        let window = v.panel.layout.unwrap();
        assert!(window.expanded && !window.docked);
        check_buttons(window);
        let at = (
            window.area.x + window.area.w - 8.,
            window.area.y + window.area.h - 8.,
        );
        assert!(v.control_button(at, 0, true));
        assert!(v.control_button((at.0 + 68., at.1 + 43.), 0, false));
        let grown = v.panel.layout.unwrap();
        assert!(grown.area.w > window.area.w && grown.area.h > window.area.h);
        assert!(v.control_button(grip(grown), 0, true));
        assert!(v.control_button((400., 790.), 0, false));
        let dock = v.panel.layout.unwrap();
        assert!(dock.docked && !dock.expanded);
        assert!(!v.panel.control_grabbed() && !v.panel.control_dragging());
        click(&mut v, center(dock, dock.action_rect(1)));
        assert_eq!(v.radio.arrays[&7].mode, Mode::Spin);
        assert_eq!(v.radio.arrays[&9].mode, Mode::Spin);
    }
}

#[test]
fn window_toggle_resizes_and_close_requires_an_inside_release() {
    let mut v = panel(100);
    let l = v.panel.layout.unwrap();
    let left = (l.area.x + 2., l.area.y + 36.);
    assert!(v.control_button(left, 0, true));
    assert!(v.control_button((left.0 - 48., left.1), 0, false));
    let wide = v.panel.layout.unwrap();
    assert_eq!(wide.area.w, l.area.w + 48.);
    assert_eq!(wide.area.x + wide.area.w, l.area.x + l.area.w);
    click(&mut v, center(wide, wide.toggle_rect()));
    let big = v.panel.layout.unwrap();
    assert!(big.expanded);
    check_buttons(big);
    let x = center(big, big.close_rect());
    assert!(v.control_button(x, 0, true));
    assert!(v.control_button((1., 1.), 0, false));
    assert!(!v.take_dismiss());
    click(&mut v, center(big, big.toggle_rect()));
    let dock = v.panel.layout.unwrap();
    assert_eq!(dock.area.w, wide.area.w);
    click(&mut v, center(dock, dock.close_rect()));
    assert!(v.take_dismiss());
    assert!(!v.take_dismiss());
}

#[test]
fn a_layout_without_a_bottom_strip_has_no_docking_target() {
    let mut spec = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
    spec.places.bar = None;
    let frame = SidebarFrame::for_layout(1280, 800, 100, &spec);
    let l = docking::Placement::default().layout(frame).unwrap();
    assert!(!l.docked && l.cap().is_none());
    assert!(l.area.y + l.area.h <= 800.);
    check_buttons(l);
}

#[test]
fn changing_hud_scale_during_a_drag_keeps_last_committed_placement() {
    let mut v = panel(100);
    let first = v.panel.layout.unwrap();
    assert!(v.control_button(grip(first), 0, true));
    assert!(v.control_motion((210., 140.)));
    assert!(v.panel.layout.unwrap().expanded);
    let next = SidebarFrame::new(1440, 900, 150);
    let fresh = v.panel.place(next).unwrap();
    assert!(fresh.docked && !fresh.expanded);
    assert!(!v.panel.control_grabbed() && v.panel.button_captured(false));
    assert!(v.control_button((0., 0.), 0, false));
    assert!(!v.panel.button_captured(false));
    assert!(!v.take_dismiss());
}

#[test]
fn drawer_with_no_room_to_expand_preserves_access_to_all_commands() {
    let mut v = panel(100);
    let frame = SidebarFrame::new(640, 480, 200);
    let l = v.panel.place(frame).unwrap();
    assert!(!l.can_expand());
    assert!(!l.docked && l.area.y + l.area.h < frame.strip().1 as f32);
    click(&mut v, center(l, l.toggle_rect()));
    assert!(!v.panel.layout.unwrap().expanded);
    click(&mut v, center(l, l.action_rect(2)));
    assert_eq!(v.radio.arrays[&7].mode, Mode::AirTrack);
    assert_eq!(v.radio.arrays[&9].mode, Mode::AirTrack);
}

#[test]
fn a_linked_tilt_adjustment_and_auto_reset_survive_undocking() {
    let mut v = panel(100);
    let l = v.panel.layout.unwrap();
    click(&mut v, center(l, l.action_rect(6)));
    assert_eq!(v.radio.arrays[&7].tilt, Some(24));
    assert_eq!(v.radio.arrays[&9].tilt, Some(24));
    assert_eq!(v.radio.arrays[&12].tilt, None);
    click(&mut v, center(l, l.toggle_rect()));
    let big = v.panel.layout.unwrap();
    click(&mut v, center(big, big.action_rect(7)));
    assert_eq!(v.radio.arrays[&7].tilt, None);
    assert_eq!(v.radio.arrays[&9].tilt, None);
}

#[test]
fn dragging_hold_projects_back_to_the_pointer_on_flat_ground() {
    use crate::render::radar_coverage::world_point;
    let mut view = panel(100);
    let layout = view.panel.layout.unwrap();
    let start = center(layout, layout.action_rect(3));
    for (i, (dx, dy)) in [
        (-40., -40.),
        (40., -40.),
        (40., 40.),
        (-40., 40.),
        (60., 30.),
        (-30., 60.),
    ]
    .into_iter()
    .enumerate()
    {
        let end = (start.0 + dx, start.1 + dy);
        assert!(view.control_button(start, 0, true));
        assert!(view.control_motion(end));
        assert!(view.control_button(end, 0, false));
        update(&mut view, 80 * (i as u32 + 1), true);
        for id in [7, 9] {
            let axis = RadarCoverage::panel_fixture_axis(view.radio.arrays[&id].bearing);
            let [x, y] = world_point(axis, 0.);
            let projected = (y - world_point([0., 0.], 0.)[1]).atan2(x);
            assert!((projected - dy.atan2(dx)).to_degrees().abs() < 1.5);
        }
    }
}
