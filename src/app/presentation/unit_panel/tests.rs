//! Docking, pointer capture and interaction with the rest of the command bar.
use super::*;

fn panel(scale: u32) -> UnitPanel {
    let mut panel = UnitPanel::default();
    panel.placement.commands_end = Some(340. * scale as f32 / 100.);
    panel.place(SidebarFrame::new(1280, 800, scale)).unwrap();
    panel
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
        let l = v.placement.layout(frame).unwrap();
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
        let l = panel(scale).placement.layout(frame).unwrap();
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
            view.reserve_strip(frame, Some(&(bar, slots)));
            let layout = view.place(frame).unwrap();
            assert!(layout.scale >= 1. && layout.width() >= docking::WIDTH - 1.);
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
            assert!(!view.over_controls((x + w / 2) as f32, (y + h / 2) as f32));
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
        let initial = view.place(frame).unwrap();
        view.reserve_panels(std::iter::once(obstruction));
        let raised = view.place(frame).unwrap();
        assert!(!raised.docked && raised.area.y + raised.area.h <= obstruction.y);
        assert!(!view.over_controls(obstruction.x + obstruction.w - 10., obstruction.y + 11.));
        check_buttons(raised);
        if w == 640 {
            assert!(!view.control_button((259., 429.), 0, true));
            assert!(!view.control_button((259., 429.), 0, false));
        }
        view.reserve_panels(std::iter::empty());
        let restored = view.place(frame).unwrap();
        assert_eq!(restored.area, initial.area);
        assert_eq!(restored.docked, initial.docked);
    }
}

#[test]
fn a_floating_drawer_returns_to_the_players_position_when_an_obstacle_closes() {
    let mut view = panel(100);
    let first = view.layout.unwrap();
    let frame = first.frame;
    click(&mut view, center(first, first.toggle_rect()));
    let window = view.place(frame).unwrap();
    let key = center(window, window.close_rect());
    assert!(view.control_button(key, 0, true));
    view.reserve_panels(std::iter::once(window.area));
    let shifted = view.place(frame).unwrap();
    assert!(shifted.expanded && shifted.area.y + shifted.area.h <= window.area.y);
    view.reserve_panels(std::iter::empty());
    assert_eq!(view.place(frame).unwrap().area, window.area);
    assert!(view.control_button(key, 0, false));
    assert_eq!(view.take_action(), None);
    click(&mut view, key);
    assert_eq!(view.take_action(), Some(Action::Dismiss));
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
        assert_eq!(l.hit(center(l, button)), Some(hit));
    }
    let (x, y) = grip(l);
    assert!(l.hit((x, y)) == Some(Hit::Grip));
}

fn grip(l: Layout) -> (f32, f32) {
    (
        l.area.x + l.area.w * 0.5,
        l.area.y + (l.grip_y() + 10.) * l.scale,
    )
}

fn click(v: &mut UnitPanel, p: (f32, f32)) {
    assert!(v.control_button(p, 0, true));
    assert!(v.control_button(p, 0, false));
    assert!(!v.button_captured(false));
}

#[test]
fn grip_moves_above_strip_then_pulls_free_and_redocks_without_a_map_band() {
    for scale in [100, 150] {
        let mut v = panel(scale);
        let initial = v.layout.unwrap();
        let from = grip(initial);
        assert!(v.control_button(from, 0, true));
        assert!(v.control_grabbed());
        v.control_motion((from.0 + 1., from.1 + 1.));
        assert!(!v.control_dragging());
        let above = (from.0 - 100., from.1 - initial.frame.strip().3 as f32 - 7.);
        assert!(v.control_motion(above) && v.control_dragging());
        assert!(v.control_button(above, 0, false));
        let up = v.layout.unwrap();
        assert!(!up.expanded && !up.docked && up.area.x < initial.area.x);
        let p = grip(up);
        assert!(v.control_button(p, 0, true));
        assert!(v.control_motion((300., 175.)));
        assert!(v.layout.unwrap().expanded);
        v.cancel_control_gesture();
        assert!(!v.layout.unwrap().expanded && !v.control_grabbed());
        assert!(v.control_button(p, 0, true));
        assert!(v.control_button((350., 175.), 0, false));
        let window = v.layout.unwrap();
        assert!(window.expanded && !window.docked);
        check_buttons(window);
        let at = (
            window.area.x + window.area.w - 8.,
            window.area.y + window.area.h - 8.,
        );
        assert!(v.control_button(at, 0, true));
        assert!(v.control_button((at.0 + 68., at.1 + 43.), 0, false));
        let grown = v.layout.unwrap();
        assert!(grown.area.w > window.area.w && grown.area.h > window.area.h);
        assert!(v.control_button(grip(grown), 0, true));
        assert!(v.control_button((400., 790.), 0, false));
        let dock = v.layout.unwrap();
        assert!(dock.docked && !dock.expanded);
        assert!(!v.control_grabbed() && !v.control_dragging());
        click(&mut v, center(dock, dock.close_rect()));
        assert_eq!(v.take_action(), Some(Action::Dismiss));
    }
}

#[test]
fn window_toggle_resizes_and_close_requires_an_inside_release() {
    let mut v = panel(100);
    let l = v.layout.unwrap();
    let left = (l.area.x + 2., l.area.y + 36.);
    assert!(v.control_button(left, 0, true));
    assert!(v.control_button((left.0 - 48., left.1), 0, false));
    let wide = v.layout.unwrap();
    assert_eq!(wide.area.w, l.area.w + 48.);
    assert_eq!(wide.area.x + wide.area.w, l.area.x + l.area.w);
    click(&mut v, center(wide, wide.toggle_rect()));
    let big = v.layout.unwrap();
    assert!(big.expanded);
    check_buttons(big);
    let x = center(big, big.close_rect());
    assert!(v.control_button(x, 0, true));
    assert!(v.control_button((1., 1.), 0, false));
    assert!(v.take_action().is_none());
    click(&mut v, center(big, big.toggle_rect()));
    let dock = v.layout.unwrap();
    assert_eq!(dock.area.w, wide.area.w);
    click(&mut v, center(dock, dock.close_rect()));
    assert_eq!(v.take_action(), Some(Action::Dismiss));
    assert!(v.take_action().is_none());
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
    let first = v.layout.unwrap();
    assert!(v.control_button(grip(first), 0, true));
    assert!(v.control_motion((210., 140.)));
    assert!(v.layout.unwrap().expanded);
    let next = SidebarFrame::new(1440, 900, 150);
    let fresh = v.place(next).unwrap();
    assert!(fresh.docked && !fresh.expanded);
    assert!(!v.control_grabbed() && v.button_captured(false));
    assert!(v.control_button((0., 0.), 0, false));
    assert!(!v.button_captured(false));
    assert!(v.take_action().is_none());
}

#[test]
fn a_small_drawer_keeps_the_close_button_when_expansion_is_unavailable() {
    let mut v = panel(100);
    let frame = SidebarFrame::new(640, 480, 200);
    let l = v.place(frame).unwrap();
    assert!(!l.can_expand());
    assert!(!l.docked && l.area.y + l.area.h < frame.strip().1 as f32);
    click(&mut v, center(l, l.toggle_rect()));
    assert!(!v.layout.unwrap().expanded);
    click(&mut v, center(l, l.close_rect()));
    assert_eq!(v.take_action(), Some(Action::Dismiss));
}
