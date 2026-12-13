//! Recorded-style sequences. In particular Android reports one contact at
//! a time even when two fingers move in parallel.
use super::*;
use winit::event::{
    DeviceId,
    TouchPhase::{Cancelled, Ended, Moved, Started},
};

const WORLD: Hit = Hit::Battlefield;
fn icon() -> Hit {
    Hit::Cameo {
        slot: 5,
        product: CameoId::Object(
            crate::sim::production::ProductionCategory::Infantry
                .build_type(crate::sim::intern::InternedId::from_index(1)),
        ),
        ready_building: false,
    }
}

fn ready() -> Hit {
    Hit::Cameo {
        slot: 0,
        product: CameoId::Object(
            crate::sim::production::ProductionCategory::Building
                .build_type(crate::sim::intern::InternedId::from_index(2)),
        ),
        ready_building: true,
    }
}

struct Trace {
    touch: ClassicTouch,
    start: Instant,
    context: Context,
}

impl Trace {
    fn new() -> Self {
        Self {
            touch: ClassicTouch::new(),
            start: Instant::now(),
            context: Context {
                hit: WORLD,
                message_lane: false,
                placing: false,
                can_fire: true,
                zoom: true,
                density: 1.0,
            },
        }
    }

    fn event(&mut self, ms: u64, id: u64, phase: TouchPhase, x: f64, hit: Hit) -> Action {
        self.at(ms, id, phase, p(x), hit)
    }

    fn at(&mut self, ms: u64, id: u64, phase: TouchPhase, location: Point, hit: Hit) -> Action {
        let touch = Touch {
            device_id: DeviceId::dummy(),
            phase,
            id,
            location,
            force: None,
        };
        self.context.hit = hit;
        self.touch
            .step(&touch, self.start + Duration::from_millis(ms), self.context)
    }
}

fn p(x: f64) -> Point {
    Point::new(x, 250.0)
}

fn aim(point: Point, release: bool) -> Action {
    Action::Aim { point, release }
}

#[test]
fn aim_at_400ms_previews_once_without_moving_and_fires_only_at_release() {
    let mut t = Trace::new();
    assert_eq!(t.event(0, 7, Started, 120., WORLD), Action::Cursor(p(120.)));
    assert!(t.touch.poll(t.start + Duration::from_millis(399)).is_none());
    assert!(!t.touch.aiming());
    assert_eq!(
        t.touch.poll(t.start + Duration::from_millis(400)),
        Some((DeviceId::dummy(), p(120.)))
    );
    assert!(t.touch.poll(t.start + Duration::from_millis(405)).is_none());
    assert!(t.touch.aiming());
    assert_eq!(t.event(600, 7, Moved, 360., WORLD), aim(p(360.), false));
    assert_eq!(t.event(710, 7, Ended, 362., WORLD), aim(p(362.), true));
    assert!(!t.touch.aiming());
    assert_eq!(t.event(711, 7, Ended, 362., WORLD), Action::None);
    t.event(900, 8, Started, 300., WORLD);
    assert_eq!(t.event(1299, 8, Ended, 300., WORLD), Action::Click(p(300.)));
    t.event(1500, 9, Started, 300., WORLD);
    assert_eq!(t.event(1900, 9, Ended, 300., WORLD), aim(p(300.), true));
}

#[test]
fn only_live_selection_on_battlefield_can_force_fire() {
    let mut t = Trace::new();
    for hit in [Hit::Control, icon(), ready()] {
        t.event(0, 1, Started, 800., hit);
        assert_eq!(t.event(580, 1, Ended, 800., hit), Action::Click(p(800.)));
    }
    t.context.can_fire = false;
    t.event(0, 1, Started, 200., WORLD);
    assert_eq!(t.event(600, 1, Ended, 200., WORLD), Action::Click(p(200.)));
    t.context.can_fire = true;
    t.event(0, 1, Started, 200., WORLD);
    t.context.can_fire = false;
    assert_eq!(t.event(600, 1, Ended, 200., WORLD), Action::None);
}

#[test]
fn aim_can_enter_or_start_in_the_message_lane_and_release_there() {
    // Android, 2424 x 1080. On the old mapper the cursor stopped at y=272.
    let top = Point::new(858., 97.);
    for from_top in [false, true] {
        let mut t = Trace::new();
        t.context.message_lane = from_top;
        let start = if from_top {
            top
        } else {
            Point::new(858., 587.)
        };
        assert_eq!(t.at(0, 1, Started, start, WORLD), Action::Cursor(start));
        t.context.message_lane = false;
        assert_eq!(
            t.touch
                .poll(t.start + Duration::from_millis(400))
                .unwrap()
                .1,
            start
        );
        assert!(t.touch.aiming());
        for (ms, y) in [(650, 440.), (770, 352.), (890, 272.), (1010, 97.)] {
            let at = Point::new(858., y);
            assert_eq!(t.at(ms, 1, Moved, at, WORLD), aim(at, false));
        }
        assert_eq!(t.at(1300, 1, Ended, top, WORLD), aim(top, true));
        assert!(!t.touch.aiming());
    }
}

#[test]
fn chat_shortcut_requires_an_unclaimed_hold_and_never_blocks_map_gestures() {
    let mut t = Trace::new();
    t.context.can_fire = false;
    t.context.message_lane = true;
    t.event(0, 1, Started, 100., WORLD);
    assert_eq!(t.event(399, 1, Ended, 100., WORLD), Action::Click(p(100.)));
    t.event(500, 1, Started, 100., WORLD);
    t.context.message_lane = false;
    assert_eq!(t.event(900, 1, Ended, 100., WORLD), Action::Chat);
    t.context.message_lane = true;
    t.event(1000, 1, Started, 100., WORLD);
    assert_eq!(
        t.event(1090, 1, Moved, 170., WORLD),
        Action::BeginDrag(p(100.), p(170.))
    );
    assert_eq!(
        t.event(1500, 1, Ended, 170., WORLD),
        Action::EndDrag(p(170.))
    );
    t.event(1600, 1, Started, 100., WORLD);
    t.context.message_lane = false;
    t.event(1650, 2, Started, 300., WORLD);
    t.event(1700, 1, Moved, 145., WORLD);
    t.event(1700, 2, Moved, 345., WORLD);
    assert_eq!(t.touch.scroll(), Some((35, 0)));
}

#[test]
fn placement_claims_the_map_before_chat_or_aim_but_never_claims_a_button() {
    let mut t = Trace::new();
    t.context.message_lane = true;
    t.context.placing = true;
    assert_eq!(
        t.event(0, 1, Started, 200., WORLD),
        Action::Place {
            icon: None,
            point: p(200.),
            release: false
        }
    );
    t.context.message_lane = false;
    assert_eq!(t.event(550, 1, Moved, 800., Hit::Control), Action::None);
    assert_eq!(t.event(600, 1, Ended, 800., Hit::Control), Action::None);
}

#[test]
fn second_contact_aborts_aim_without_a_deselect_or_a_stale_shot() {
    for (first, last) in [(1, 2), (2, 1)] {
        let mut t = Trace::new();
        t.event(0, 1, Started, 100., WORLD);
        assert_eq!(t.event(450, 2, Started, 300., WORLD), Action::None);
        assert!(!t.touch.aiming());
        assert_eq!(
            t.event(490, first, Ended, first as f64 * 200. - 100., WORLD),
            Action::None
        );
        assert_eq!(
            t.event(990, last, Ended, last as f64 * 200. - 100., WORLD),
            Action::None
        );
    }
}

#[test]
fn right_tap_uses_first_point_once_in_either_release_order() {
    for (first, last) in [(1, 2), (2, 1)] {
        let mut t = Trace::new();
        t.event(0, 1, Started, 100., WORLD);
        t.event(35, 2, Started, 200., WORLD);
        assert_eq!(
            t.event(120, first, Ended, first as f64 * 100., WORLD),
            Action::Right(p(100.), WORLD)
        );
        assert_eq!(
            t.event(160, last, Ended, last as f64 * 100., WORLD),
            Action::None
        );
    }
}

#[test]
fn a_classic_radar_drag_uses_the_minimap_release_guard() {
    let mut t = Trace::new();
    let mut mapper = super::super::TouchMouseMapper::new();
    let radar = Hit::Minimap;
    t.event(0, 1, Started, 800., radar);
    assert!(!t.touch.dragging());
    assert_eq!(t.event(30, 1, Ended, 800., radar), Action::Click(p(800.)));
    t.event(100, 1, Started, 800., radar);
    assert_eq!(
        t.event(150, 1, Moved, 850., radar),
        Action::BeginDrag(p(800.), p(850.))
    );
    mapper.classic = t.touch;
    assert!(mapper.minimap_drag(true, true));
    assert!(!mapper.minimap_drag(false, true));
    t.touch = mapper.classic;
    assert_eq!(
        t.event(170, 1, Ended, 850., radar),
        Action::EndDrag(p(850.))
    );
    assert!(!t.touch.dragging());
    t.event(200, 1, Started, 800., radar);
    assert_eq!(t.event(220, 1, Ended, 850., radar), Action::None);
    t.event(300, 1, Started, 800., radar);
    t.event(320, 1, Moved, 850., radar);
    assert_eq!(t.event(350, 2, Started, 300., WORLD), Action::CancelDrag);
    assert!(!t.touch.dragging());
}

#[test]
fn radar_right_click_and_a_sidebar_touch_never_start_a_scroll() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 800., Hit::Minimap);
    t.event(50, 2, Started, 200., WORLD);
    assert_eq!(
        t.event(130, 2, Ended, 200., WORLD),
        Action::Right(p(800.), Hit::Minimap)
    );
    assert_eq!(t.event(150, 1, Ended, 800., Hit::Minimap), Action::None);
    t.event(300, 1, Started, 200., WORLD);
    t.event(340, 2, Started, 800., icon());
    t.event(400, 1, Moved, 160., WORLD);
    t.event(400, 2, Moved, 760., icon());
    assert!(t.touch.scroll().is_none());
    assert_eq!(t.event(450, 2, Ended, 760., icon()), Action::None);
    assert_eq!(t.event(460, 1, Ended, 160., WORLD), Action::None);
}

#[test]
fn an_icon_joining_an_aim_cancels_the_shot_and_targets_only_the_icon() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 100., WORLD);
    assert!(t.touch.poll(t.start + Duration::from_millis(420)).is_some());
    assert!(t.touch.aiming());
    assert_eq!(t.event(490, 2, Started, 800., icon()), Action::None);
    assert!(!t.touch.aiming());
    assert_eq!(
        t.event(565, 2, Ended, 800., icon()),
        Action::Right(p(800.), icon())
    );
    assert_eq!(t.event(960, 1, Ended, 100., WORLD), Action::None);
}

#[test]
fn one_finger_on_icon_in_either_order_and_parked_icon_can_repeat() {
    for icon_first in [true, false] {
        let mut t = Trace::new();
        if icon_first {
            t.event(0, 1, Started, 800., icon());
            t.event(800, 2, Started, 200., WORLD);
        } else {
            t.event(0, 2, Started, 200., WORLD);
            t.event(80, 1, Started, 800., icon());
        }
        for i in 0..3 {
            let at = (if icon_first { 800 } else { 80 }) + i * 110;
            if i > 0 {
                t.event(at, 2, Started, 200., WORLD);
            }
            assert_eq!(
                t.event(at + 60, 2, Ended, 200., WORLD),
                Action::Right(p(800.), icon())
            );
        }
        assert_eq!(t.event(1500, 1, Ended, 800., icon()), Action::None);
    }
    let mut t = Trace::new();
    t.event(0, 1, Started, 800., icon());
    t.event(40, 2, Started, 850., ready());
    assert_eq!(t.event(80, 1, Ended, 800., icon()), Action::None);
    assert_eq!(t.event(90, 2, Ended, 850., ready()), Action::None);
}

#[test]
fn a_shared_pause_stops_scrolling_even_when_the_menu_receives_both_lifts() {
    let mut t = Trace::new();
    t.context.placing = true;
    t.event(0, 1, Started, 100., WORLD);
    t.event(10, 2, Started, 300., WORLD);
    t.event(90, 1, Moved, 145., WORLD);
    t.event(90, 2, Moved, 345., WORLD);
    let mut input = MatchInputState::new(Default::default());
    assert!(input.begin_building_placement("GAPOWR", 42, Default::default()));
    input.touch_mapper_mut().classic = t.touch;
    assert!(!cancel_if_blocked(&mut input, true));
    assert!(input.touch_mapper().classic.scroll().is_some());
    assert!(cancel_if_blocked(&mut input, false));
    for (id, x) in [(1, 145.), (2, 345.)] {
        let up = Touch {
            device_id: DeviceId::dummy(),
            phase: Ended,
            id,
            location: p(x),
            force: None,
        };
        let output = input.touch_mapper_mut().translate(&up, t.start, true, 1.);
        assert!(output.events.iter().all(Option::is_none));
    }
    assert!(!cancel_if_blocked(&mut input, true));
    assert_eq!(input.armed_building_type(), Some("GAPOWR"));
    assert!(!input.touch_mapper().classic.active());
    assert_eq!(input.touch_mapper().classic.scroll(), None);
    input.cancel_building_placement();
    t.context.placing = false;
    t.touch = std::mem::replace(&mut input.touch_mapper_mut().classic, ClassicTouch::new());
    t.event(600, 1, Started, 200., WORLD);
    assert_eq!(t.event(650, 1, Ended, 200., WORLD), Action::Click(p(200.)));
}

#[test]
fn parallel_pan_runs_at_rest_reverses_and_stops_when_lifted() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 100., WORLD);
    t.event(15, 2, Started, 300., WORLD);
    assert_eq!(t.event(100, 1, Moved, 145., WORLD), Action::None);
    assert_eq!(t.event(100, 2, Moved, 345., WORLD), Action::None);
    let velocity = Some((35, 0));
    assert_eq!(t.touch.scroll(), velocity);
    assert!(t.touch.poll(t.start + Duration::from_secs(2)).is_none());
    assert_eq!(t.touch.scroll(), velocity);
    // A large change of spread cannot turn a latched scroll into zoom.
    assert_eq!(t.event(2010, 1, Moved, 55., WORLD), Action::None);
    assert_eq!(t.touch.scroll(), Some((0, 0)));
    t.event(2010, 2, Moved, 255., WORLD);
    assert_eq!(t.touch.scroll(), Some((-35, 0)));
    assert_eq!(t.event(2020, 2, Ended, 255., WORLD), Action::None);
    assert_eq!(t.touch.scroll(), None);
    assert_eq!(t.event(2100, 1, Ended, 55., WORLD), Action::None);
}

#[test]
fn pinch_anchors_zoom_does_not_scroll_and_respects_setting() {
    for enabled in [true, false] {
        let mut t = Trace::new();
        t.context.zoom = enabled;
        t.event(0, 1, Started, 100., WORLD);
        t.event(10, 2, Started, 300., WORLD);
        t.event(50, 1, Moved, 70., WORLD);
        let result = t.event(50, 2, Moved, 330., WORLD);
        if enabled {
            assert_eq!(
                result,
                Action::Camera(Pinch {
                    origin: p(200.),
                    from: p(200.),
                    to: p(200.),
                    scale: 1.3,
                })
            );
            t.event(85, 1, Moved, 170., WORLD);
            let Action::Camera(step) = t.event(85, 2, Moved, 430., WORLD) else {
                panic!()
            };
            assert_eq!(step.from, step.to);
        } else {
            assert_eq!(result, Action::None);
        }
        assert!(t.touch.scroll().is_none());
        assert_eq!(t.event(150, 1, Ended, 70., WORLD), Action::None);
        assert_eq!(t.event(180, 2, Ended, 330., WORLD), Action::None);
    }
}

#[test]
fn third_finger_reanchors_then_grabs_one_to_one_and_never_downgrades() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 100., WORLD);
    t.event(5, 2, Started, 200., WORLD);
    t.event(30, 1, Moved, 140., WORLD);
    t.event(30, 2, Moved, 240., WORLD);
    assert!(t.touch.scroll().is_some());
    assert_eq!(t.event(100, 3, Started, 340., WORLD), Action::None);
    assert!(t.touch.scroll().is_none());
    for id in 1..=3 {
        let Action::Camera(step) = t.event(150, id, Moved, id as f64 * 100. + 70., WORLD) else {
            panic!()
        };
        assert_eq!(step.origin, p(240.));
        assert_eq!(step.to.x - step.from.x, 10.);
        assert_eq!(step.scale, 1.);
    }
    t.event(160, 2, Ended, 270., WORLD);
    assert_eq!(t.event(170, 3, Moved, 500., WORLD), Action::None);
    assert_eq!(t.event(175, 1, Moved, 300., WORLD), Action::None);
    assert_eq!(t.event(180, 1, Ended, 300., WORLD), Action::None);
    assert_eq!(t.event(200, 3, Ended, 500., WORLD), Action::None);
    assert!(t.touch.scroll().is_none());
}

#[test]
fn drag_from_icon_and_tap_then_drag_share_position_and_release() {
    for direct in [true, false] {
        let mut t = Trace::new();
        t.event(0, 1, Started, 800., ready());
        if !direct {
            assert_eq!(t.event(80, 1, Ended, 800., ready()), Action::Click(p(800.)));
            t.context.placing = true;
        }
        assert_eq!(
            t.event(220, 1, if direct { Moved } else { Started }, 400., WORLD),
            Action::Place {
                icon: direct.then_some((p(800.), ready())),
                point: p(400.),
                release: false
            }
        );
        t.context.placing = true;
        assert_eq!(
            t.event(750, 1, Moved, 405., WORLD),
            Action::Place {
                icon: None,
                point: p(405.),
                release: false
            }
        );
        assert_eq!(
            t.event(800, 1, Ended, 405., WORLD),
            Action::Place {
                icon: None,
                point: p(405.),
                release: true
            }
        );
    }
}

#[test]
fn target_offsets_scale_with_density_and_clamp_to_the_field() {
    let bounds = [10., 20., 799., 499.];
    let mut t = Trace::new();
    let mut target =
        |raw, offset, density| t.touch.target_point(raw, offset, density, bounds, t.start);
    assert_eq!(target(p(200.), [-24, -32], 2.), Point::new(152., 186.));
    assert_eq!(target(p(200.), [0, 0], 3.), p(200.));
    assert_eq!(target(p(770.), [40, 10], 2.), Point::new(799., 270.));
    assert_eq!(target(p(11.), [-24, -32], 1.), Point::new(10., 218.));
}

#[test]
fn aim_and_build_share_the_preview_and_scroll_only_at_the_raw_finger() {
    let bounds = [0., 0., 2044., 1009.];
    let offset = [-24, -32];
    let density = 2.625;
    for placing in [false, true] {
        let mut t = Trace::new();
        t.context.placing = placing;
        let raw = Point::new(858., 140.);
        let origin = t.start;
        let time = |ms| origin + Duration::from_millis(ms);
        let start = t.at(0, 1, Started, raw, WORLD);
        if placing {
            assert!(matches!(start, Action::Place { release: false, .. }));
        } else {
            assert_eq!(t.touch.poll(time(400)).unwrap().1, raw);
        }
        // The projection is clamped to the top, but the finger is outside the band.
        assert_eq!(
            t.touch
                .target_point(raw, [-24, -64], density, bounds, time(400)),
            Point::new(795., 0.)
        );
        assert!(t.touch.edge_velocity(time(1100)).is_none());
        // The right edge is the sidebar boundary. Even with a leftward
        // offset, a finger on that boundary must scroll to the right.
        let near = Point::new(2018., 570.);
        t.at(1200, 1, Moved, near, WORLD);
        t.touch
            .target_point(near, offset, density, bounds, time(1200));
        assert!(t.touch.edge_velocity(time(1399)).is_none());
        let (slow, y) = t.touch.edge_velocity(time(1700)).unwrap();
        assert!(slow > 0. && y == 0.);
        let edge = Point::new(2044., 570.);
        t.at(1800, 1, Moved, edge, WORLD);
        let preview = t
            .touch
            .target_point(edge, offset, density, bounds, time(1800));
        assert_eq!(preview, Point::new(1981., 486.));
        let (fast, y) = t.touch.edge_velocity(time(1800)).unwrap();
        assert!(fast > slow && y == 0.);
        let commit = t.at(1900, 1, Ended, edge, WORLD);
        if placing {
            assert!(matches!(commit, Action::Place { release: true, .. }));
        } else {
            assert_eq!(commit, aim(edge, true));
        }
        assert_eq!(
            t.touch
                .target_point(edge, offset, density, bounds, time(1900)),
            preview
        );
        assert!(t.touch.edge_velocity(time(2500)).is_none());
    }
}

#[test]
fn edge_scroll_reaches_in_from_top_and_sides_but_keeps_the_bottom_strip_narrow() {
    // Window pixels at 2.625 px/dp. A finger 32 dp from the glass or
    // sidebar scrolls at one third speed, even with a shifted viewport.
    let bounds = [12., 8., 2056., 1017.];
    let [left, top, right, bottom] = bounds;
    let dp = 2.625;
    let now = Instant::now();
    let velocity =
        |x, y| EdgeScroll::track(None, Point::new(x, y), bounds, dp, now).map(|e| (e.vx, e.vy));
    assert_eq!(velocity(900., top + 32. * dp), Some((0., -70.)));
    assert_eq!(velocity(left + 32. * dp, 490.), Some((-70., 0.)));
    assert_eq!(velocity(right - 32. * dp, 490.), Some((70., 0.)));
    assert_eq!(velocity(900., bottom - 32. * dp), None);
    assert_eq!(velocity(900., bottom - 10. * dp), Some((0., 105.)));
    // At the inner boundary (48 dp, or 20 dp above the command bar)
    // the camera must stay still.
    assert_eq!(velocity(left + 48. * dp, top + 48. * dp), None);
    assert_eq!(velocity(right - 48. * dp, bottom - 20. * dp), None);
}

#[test]
fn edge_scroll_stops_on_retreat_control_cancel_or_second_finger() {
    for (id, phase, x, hit) in [
        (1, Moved, 100., WORLD),
        (1, Moved, 801., Hit::Control),
        (1, Cancelled, 1., WORLD),
        (2, Started, 300., WORLD),
    ] {
        let mut t = Trace::new();
        let now = t.start + Duration::from_millis(400);
        let bounds = [0., 0., 799., 499.];
        t.event(0, 1, Started, 1., WORLD);
        let (_, raw) = t.touch.poll(now).unwrap();
        t.touch.target_point(raw, [0, 0], 1., bounds, now);
        assert!(
            t.touch
                .edge_velocity(now + Duration::from_millis(500))
                .unwrap()
                .0
                < 0.
        );
        if let Action::Aim { point, .. } = t.event(1000, id, phase, x, hit) {
            t.touch
                .target_point(point, [0, 0], 1., bounds, now + Duration::from_millis(600));
        }
        assert!(
            t.touch
                .edge_velocity(now + Duration::from_secs(1))
                .is_none()
        );
    }
}

#[test]
fn placement_second_tap_cancels_only_preview_pan_preserves_it() {
    for pan in [false, true] {
        let mut t = Trace::new();
        t.context.placing = true;
        t.event(0, 1, Started, 300., WORLD);
        t.event(550, 2, Started, 600., WORLD);
        if pan {
            t.event(580, 1, Moved, 350., WORLD);
            t.event(580, 2, Moved, 650., WORLD);
        }
        assert_eq!(
            t.event(610, 2, Ended, 600., WORLD),
            if pan {
                Action::None
            } else {
                Action::CancelPlacement
            }
        );
        assert_eq!(t.event(680, 1, Ended, 300., WORLD), Action::None);
    }
}

#[test]
fn interrupted_box_and_cancelled_contacts_leave_no_button_or_scroll() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 300., WORLD);
    assert_eq!(
        t.event(60, 1, Moved, 400., WORLD),
        Action::BeginDrag(p(300.), p(400.))
    );
    assert_eq!(t.event(110, 2, Started, 600., WORLD), Action::CancelDrag);
    assert_eq!(t.event(135, 2, Ended, 600., WORLD), Action::None);
    assert_eq!(t.event(210, 1, Ended, 400., WORLD), Action::None);
    t.event(400, 1, Started, 300., WORLD);
    assert_eq!(t.event(830, 1, Cancelled, 300., WORLD), Action::None);
    assert!(!t.touch.active() && !t.touch.aiming() && t.touch.scroll().is_none());
}

#[test]
fn touches_on_black_bars_do_not_click_the_nearest_map_cell_or_control() {
    let mut t = Trace::new();
    assert_eq!(t.event(0, 1, Started, 0., Hit::Outside), Action::None);
    assert_eq!(t.event(10, 2, Started, 400., WORLD), Action::None);
    assert_eq!(t.event(40, 2, Ended, 400., WORLD), Action::None);
    assert_eq!(t.event(50, 1, Ended, 0., Hit::Outside), Action::None);
    t.event(100, 1, Started, 400., WORLD);
    t.event(110, 2, Started, 0., Hit::Outside);
    assert_eq!(t.event(150, 1, Ended, 400., WORLD), Action::None);
    assert_eq!(t.event(160, 2, Ended, 0., Hit::Outside), Action::None);
    t.event(240, 1, Started, 2., WORLD);
    assert_eq!(t.event(280, 1, Ended, 0., Hit::Outside), Action::None);
}

#[test]
fn a_paused_classic_drag_drops_the_synthetic_button_with_its_capture() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 100., WORLD);
    t.event(20, 1, Moved, 200., WORLD);
    let mut input = MatchInputState::new(Default::default());
    input.touch_mapper_mut().classic = t.touch;
    assert!(input.tactical_mouse_mut().begin_left_press());
    assert!(cancel_if_blocked(&mut input, false));
    assert!(!input.tactical_mouse().left_held());
    assert!(!input.tactical_mouse().is_captured());
    assert!(!input.touch_mapper().classic.active());
}

#[test]
fn dragging_a_second_ready_icon_cannot_place_the_pending_building() {
    let mut t = Trace::new();
    let mut input = MatchInputState::new(Default::default());
    assert!(input.begin_building_placement("GAPOWR", 42, Default::default()));
    t.context.placing = input.armed_building_type().is_some();
    for with_move in [true, false] {
        t.event(0, 1, Started, 800., ready());
        if with_move {
            assert_eq!(t.event(50, 1, Moved, 400., WORLD), Action::None);
            assert_eq!(t.event(70, 1, Moved, 350., WORLD), Action::None);
        }
        assert_eq!(t.event(90, 1, Ended, 300., WORLD), Action::None);
    }
    assert!(matches!(
        t.event(120, 1, Started, 300., WORLD),
        Action::Place {
            icon: None,
            release: false,
            ..
        }
    ));
    assert!(matches!(
        t.event(150, 1, Ended, 300., WORLD),
        Action::Place {
            icon: None,
            release: true,
            ..
        }
    ));
}

#[test]
fn a_parked_icon_cannot_cancel_its_replacement_in_the_same_slot() {
    let mut t = Trace::new();
    t.event(0, 1, Started, 800., icon());
    t.event(40, 2, Started, 200., WORLD);
    let first = t.event(90, 2, Ended, 200., WORLD);
    assert_eq!(first.recheck(|_| icon()), Action::Right(p(800.), icon()));
    t.event(110, 2, Started, 200., WORLD);
    let repeat = t.event(140, 2, Ended, 200., WORLD);
    let replacement = Hit::Cameo {
        slot: 5,
        product: CameoId::Object(
            crate::sim::production::ProductionCategory::Infantry
                .build_type(crate::sim::intern::InternedId::from_index(3)),
        ),
        ready_building: false,
    };
    assert_eq!(repeat.recheck(|_| replacement), Action::None);
    assert_eq!(repeat.recheck(|_| WORLD), Action::None);
}
