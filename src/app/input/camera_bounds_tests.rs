//! VERA viewport adaptation, distinct from the native small-map clamp.
use super::*;

#[test]
fn saved_zoom_respects_the_wheel_preference_without_moving_the_center_or_focus() {
    let viewport = (641, 481);
    let mut pending = PendingCameraScroll::default();
    assert!(pending.focus_on((100., 200.), [8192, 4096, 0], 2, (640., 480.), 0.8));
    pending.last_ai_frame = 42;
    let saved = pending.saved_view((2100., 1600.), 0.8);
    validate_saved_tactical_view(&saved).unwrap();

    for (enabled, expected_zoom) in [(false, 1.0), (true, saved.zoom)] {
        let mut input = crate::app::input::state::MatchInputState::new(Default::default());
        input.pending_camera_scroll_mut().request((99., -80.));
        restore_camera_input(&mut input, &saved, viewport, enabled, MIN_ZOOM);
        assert_eq!(input.zoom_level(), expected_zoom);
        assert_eq!(input.zoom_target(), expected_zoom);
        let center = tactical_camera_center(
            (input.camera_x(), input.camera_y()),
            viewport.0 as f32,
            viewport.1 as f32,
            input.zoom_level(),
        );
        assert_eq!(center, (2100., 1600.));
        assert_eq!(input.pending_camera_scroll().world_pixels, (0., 0.));
        assert_eq!(
            input
                .pending_camera_scroll()
                .saved_view(center, input.zoom_level()),
            crate::sim::snapshot::SavedTacticalView {
                zoom: expected_zoom,
                ..saved.clone()
            },
            "focus and last-AI-frame survive the player zoom override"
        );
    }
}

#[test]
fn oversized_view_is_centered_and_repeated_clamps_are_stable() {
    // Shifted world rectangle; the horizontal camera margin is still 30 px.
    let area = (130., 200., 1800., 1305.);
    for (viewport, zoom) in [
        ((2392., 1568.), 1.), // 2560x1600, normal sidebar and command bar
        ((2392., 1408.), 1.), // 2560x1440
        ((1196., 784.), 0.5),
        ((4784., 3136.), 2.),
    ] {
        for seed in [(-10000., -10000.), (0., 0.), (10000., 10000.)] {
            let mut point = clamp_camera_point_to_rect(seed, area, viewport, zoom);
            let center = tactical_camera_center(point, viewport.0, viewport.1, zoom);
            assert_eq!(center, (1000., 852.5));
            for _ in 0..60 {
                let next = clamp_camera_point_to_rect(point, area, viewport, zoom);
                assert_eq!(next, point, "idle frame must not move the camera");
                point = next;
            }
        }
    }
}

#[test]
fn only_the_oversized_axis_is_fixed_and_fitting_axes_still_scroll() {
    let area = (130., 200., 1800., 1305.);
    for (viewport, low, high) in [
        ((2392., 1000.), (-196., 200.), (-196., 505.)),
        ((1200., 1568.), (100., 68.5), (700., 68.5)),
        ((1800., 1305.), (100., 200.), (100., 200.)),
        ((1200., 1000.), (100., 200.), (700., 505.)),
    ] {
        assert_eq!(
            clamp_camera_point_to_rect((-10000., -10000.), area, viewport, 1.),
            low
        );
        assert_eq!(
            clamp_camera_point_to_rect((10000., 10000.), area, viewport, 1.),
            high
        );
        assert_eq!(clamp_camera_point_to_rect(low, area, viewport, 1.), low);
        assert_eq!(clamp_camera_point_to_rect(high, area, viewport, 1.), high);
    }
    assert_eq!(
        clamp_camera_point_to_rect((400., 350.), area, (1200., 1000.), 1.),
        (400., 350.)
    );
}

#[test]
fn oversized_local_bounds_keep_scroll_and_cinematic_focus_stable() {
    let bounds = crate::map::playfield::PlayfieldBounds::from_normalized_local_size(10, 0, 0, 4, 4);
    let viewport = (640., 480.);
    let clamp = |point| clamp_camera_point_to_local_bounds(point, bounds, viewport, 1.);
    let mut current = clamp((0., 0.));
    let centered = current;
    let mut pending = PendingCameraScroll::default();
    for direction in [ScrollDir::N, ScrollDir::E, ScrollDir::S, ScrollDir::W] {
        let delta = OCTANT_DELTA[scroll_dir_octant(direction)];
        pending.request((delta.0 * 21., delta.1 * 21.));
        current = pending.commit(current, (0., 0.), clamp);
        assert_eq!(current, centered);
        assert!(!requested_scroll_survives_clamp(
            centered, current, direction
        ));
        assert!(pending.is_idle());
    }
    assert!(pending.focus_on(current, [25600, 25600, 0], 4, viewport, 1.));
    for frame in 0..30 {
        current = pending.advance_ai(
            current,
            (0., 0.),
            CameraAiFrame {
                frame,
                scenario_started: true,
                replay_blocked: false,
            },
            viewport,
            1.,
            clamp,
        );
        assert_eq!(current, centered, "focus frame {frame}");
        assert_eq!(clamp(current), current, "render frame {frame}");
    }
    assert!(
        pending.is_idle(),
        "focus still completes while the camera is fixed"
    );
}

#[test]
fn zoom_floor_covers_the_viewport_without_exposing_outside_map_edges() {
    for (view, map) in [
        ((1198., 736.), (7200., 3735.)),
        ((560., 992.), (19200., 9735.)),
        ((3392., 904.), (6000., 13035.)),
        ((3272., 1440.), (7200., 3600.)),
        ((472., 448.), (30720., 15495.)),
        ((1200., 700.), (1200., 700.)),
    ] {
        let floor = whole_map_zoom(view, map);
        // At full zoom-out neither axis shows more than the playable map, and
        // the limiting axis touches the playable map's edges exactly.
        assert!(view.0 / floor <= map.0, "x overruns map for {view:?} / {map:?}");
        assert!(view.1 / floor <= map.1, "y overruns map for {view:?} / {map:?}");
        let fill = (map.0 * floor / view.0).min(map.1 * floor / view.1);
        assert!((fill - 1.0).abs() < 1e-5, "limiting axis fill {fill}");
        let area = (-120., 75., map.0, map.1);
        let (x_min, y_min, area_w, area_h) = shown_world_rect(area);
        for point in [(-1e6, -1e6), (1e6, 1e6)] {
            let (x, y) = clamp_camera_point_to_rect(point, area, view, floor);
            assert!(x >= x_min && x + view.0 / floor <= x_min + area_w + 1e-3);
            assert!(y >= y_min && y + view.1 / floor <= y_min + area_h + 1e-3);
        }
    }
    assert_eq!(whole_map_zoom((1500., 900.), (360., 315.)), 1.0);
    assert_eq!(whole_map_zoom((0., 0.), (360., 315.)), 0.5);
}

#[test]
fn zoomed_out_panning_stays_inside_map_edges_and_outside_map_still_rejects_oversized_bars() {
    let area = (30., 0., 7200., 3600.);
    let view = (1000., 600.);
    let limit = |p, zoom| clamp_camera_point_to_rect(p, area, view, zoom);
    assert_eq!(limit((-500., -500.), 1.), (0., 0.));
    let low = limit((-1e6, -1e6), 0.25);
    let high = limit((1e6, 1e6), 0.25);
    assert_eq!(low, (0., 0.));
    assert_eq!(high, (3200., 1200.));
    let mut input = MatchInputState::new(Default::default());
    input.set_zoom_immediate(0.25);
    input.set_camera_position(-200., -120.);
    for (x, y, outside) in [
        (49., 30., true),
        (50., 29., true),
        (50., 30., false),
        (1849., 929., false),
        (1850., 929., true),
        (1849., 930., true),
    ] {
        input.set_cursor_position(x, y);
        assert_eq!(outside_map(&input, shown_world_rect(area)), outside);
    }
}

#[test]
fn rounded_camera_clamp_never_exposes_outside_map_edge_pixels() {
    use crate::ui::main_menu_dialogs::options::ZoomGeometry;

    // Exercise Options Resolution Zoom > 100%, left-sidebar non-zero tactical
    // origins, ultrawide viewports, and fractional zooms (including single 3%
    // steps and max zoom 4.0) against both the shader's rounded-camera
    // `world_block_corner` projection and `outside_map`.
    let cases = [
        // (area, origin_px, view_px, zoom_percent)
        ((30., 0., 7200., 3600.), (0., 0.), (1112., 720.), 150u32), // 1920x1080 @ 150%
        ((30., 0., 7200., 3600.), (0., 0.), (792., 540.), 200),     // 1920x1080 @ 200%
        ((30., 0., 7200., 3600.), (168., 0.), (1752., 1080.), 100), // left sidebar @ 100%
        ((30., 0., 7200., 3600.), (168., 0.), (1752., 1080.), 150), // left sidebar @ 150%
        ((30., 0., 7200., 3600.), (0., 0.), (1750., 1080.), 100),   // zoom=4.0 edge repro
        ((30., 0., 7200., 3600.), (0., 0.), (3272., 1440.), 100),   // 3440x1440 ultrawide
        ((30., 0., 7200., 3600.), (33., 19.), (1001., 601.), 225),  // fractional scale & odd dims
    ];
    for (area, origin, view, percent) in cases {
        let shown = shown_world_rect(area);
        let floor = whole_map_zoom_for(origin, view, (area.2, area.3));
        let scale = percent as f32 / 100.0;
        let frame = (percent != 100).then_some(ZoomGeometry {
            percent,
            src_width: (origin.0 + view.0) as u32 + 168,
            src_height: (origin.1 + view.1) as u32,
            origin: (0, 0),
        });
        let mut zooms = vec![
            floor, 1.0, 1.03, 1.15, 1.25, 1.5, 2.37, 3.03, 3.5, MAX_ZOOM,
        ];
        let mut z = 1.0_f32;
        for _ in 0..40 {
            z = (z / 1.03).max(floor);
            zooms.push(z);
        }
        zooms.push(0.9739); // glide zoom that rounded off-edge with left sidebar
        for zoom in zooms {
            let lo = clamp_camera_point_to_rect_with_origin((-1e6, -1e6), area, origin, view, zoom);
            let hi = clamp_camera_point_to_rect_with_origin((1e6, 1e6), area, origin, view, zoom);
            let mut seeds = vec![lo, hi];
            for eps in [0.01_f32, 0.49, 0.51, 0.99] {
                if lo.0 + eps <= hi.0 && lo.1 + eps <= hi.1 {
                    seeds.push((lo.0 + eps, lo.1 + eps));
                    seeds.push((hi.0 - eps, hi.1 - eps));
                }
            }
            for seed in seeds {
                let cam = clamp_camera_point_to_rect_with_origin(seed, area, origin, view, zoom);
                let mut input = MatchInputState::new(Default::default());
                input.set_zoom_immediate(zoom);
                input.set_camera_position(cam.0, cam.1);
                // First and last visible target pixel indices inside the actual
                // tactical scissor (`scale_frame_rect`).
                let target = (
                    ((origin.0 + view.0 + 168.0) * scale).ceil() as u32,
                    ((origin.1 + view.1) * scale).ceil() as u32,
                );
                let [sx, sy, sw, sh] = crate::render::upscale_pass::scale_frame_rect(
                    scale,
                    target,
                    (origin.0 as u32, origin.1 as u32, view.0 as u32, view.1 as u32),
                );
                let first_tx = sx as f32;
                let last_tx = (sx + sw - 1) as f32;
                let first_ty = sy as f32;
                let last_ty = (sy + sh - 1) as f32;
                // Check shader world_block_corner (including integer
                // subpixel_offset when zoomed in) against target pixel centres.
                let cam_r = (cam.0.round() + 0.0, cam.1.round() + 0.0);
                let eff = zoom * scale;
                let shift = if eff == 1.0 { 0.0 } else { 1.0 / 64.0 };
                let [sub_x, sub_y] = crate::render::batch::camera_subpixel_offset(
                    [cam.0, cam.1],
                    [cam_r.0, cam_r.1],
                    eff,
                );
                let left_edge = (shown.0 - cam_r.0) * eff + shift + sub_x;
                let right_edge = (shown.0 + shown.2 - cam_r.0) * eff + shift + sub_x;
                let top_edge = (shown.1 - cam_r.1) * eff + shift + sub_y;
                let bottom_edge = (shown.1 + shown.3 - cam_r.1) * eff + shift + sub_y;
                assert!(
                    left_edge <= first_tx + 0.5 && right_edge > last_tx + 0.5,
                    "x edge sliver for origin={origin:?} view={view:?} {percent}% zoom={zoom} cam={cam:?} sub={sub_x}: [{left_edge}, {right_edge}) vs [{first_tx}, {last_tx}]"
                );
                assert!(
                    top_edge <= first_ty + 0.5 && bottom_edge > last_ty + 0.5,
                    "y edge sliver for origin={origin:?} view={view:?} {percent}% zoom={zoom} cam={cam:?} sub={sub_y}: [{top_edge}, {bottom_edge}) vs [{first_ty}, {last_ty}]"
                );
                // Check production cursor outside_map at all four scissor corners.
                for pixel in [
                    (first_tx, first_ty),
                    (last_tx, first_ty),
                    (first_tx, last_ty),
                    (last_tx, last_ty),
                ] {
                    input.set_cursor_from_window(pixel, frame, false);
                    assert!(
                        !outside_map(&input, shown),
                        "outside_map rejected edge pixel {pixel:?} for origin={origin:?} view={view:?} {percent}% zoom={zoom} cam={cam:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn clicks_follow_the_rendered_pixel_at_half_pixel_map_edges() {
    use crate::ui::main_menu_dialogs::options::ZoomGeometry;

    let mut input = MatchInputState::new(Default::default());
    input.set_zoom_immediate(0.25);
    let scaled = ZoomGeometry {
        percent: 150,
        src_width: 800,
        src_height: 600,
        origin: (25, 30),
    };
    let high_dpi = ZoomGeometry {
        percent: 350,
        ..scaled
    };
    for (frame, camera, left, top, width, height) in [
        (None, (-202., -122.), 50, 30, 300, 150),
        (Some(scaled), (-204., -124.), 76, 46, 450, 225),
        // The first visible x (31) rounds down after a divide and multiply by 3.5.
        (Some(high_dpi), (-35., -71.), 30, 61, 1050, 525),
    ] {
        input.set_camera_position(camera.0, camera.1);
        let (ox, oy) = frame.map_or((0, 0), |f| f.origin);
        // Left and top are the last black pixels before the map starts.
        for (x, y, outside) in [
            (left, top + 1, true),
            (left + 1, top, true),
            (left + 1, top + 1, false),
            (left + width, top + height, false),
            (left + width + 1, top + height, true),
            (left + width, top + height + 1, true),
        ] {
            let pixel = ((ox + x) as f32, (oy + y) as f32);
            input.set_cursor_from_window(pixel, frame, false);
            assert_eq!(
                outside_map(&input, (0., 0., 1200., 600.)),
                outside,
                "frame {frame:?} at {pixel:?}"
            );
        }
    }
}

#[test]
fn wheel_progress_depends_on_elapsed_time_and_keeps_the_active_anchor_fixed() {
    for lines in [-1.0, 0.5, 1.0] {
        let anchor = if lines < 0.0 {
            TEST_VIEWPORT_CENTRE
        } else {
            [640., 100.]
        };
        let mut reference = None;
        for hz in [30, 60, 120, 144, 240, 2_000] {
            let mut input = MatchInputState::new(Default::default());
            input.set_camera_position(300., 200.);
            input.set_cursor_position(640., 100.);
            wheel_event(&mut input, lines);
            let target = input.zoom_target();
            let mut elapsed = 0.0_f64;
            while elapsed < 0.229 {
                let dt = (1.0 / f64::from(hz)).min(0.229 - elapsed);
                let before = input.zoom_level();
                advance_zoom(&mut input, MIN_ZOOM, dt);
                let zoom = input.zoom_level();
                assert!((before.min(target)..=before.max(target)).contains(&zoom));
                for (world, camera, screen) in [
                    (300. + anchor[0], input.camera_x(), anchor[0]),
                    (200. + anchor[1], input.camera_y(), anchor[1]),
                ] {
                    assert!(((world - camera) * zoom - screen).abs() < 0.001);
                }
                // The normal post-pass bounds check writes the clamped values.
                input.set_zoom_level(zoom);
                input.set_zoom_target(target);
                elapsed += dt;
            }
            let progress = input.zoom_level().ln() / target.ln();
            assert!(
                (0.89..0.91).contains(&progress),
                "{lines} lines at {hz} Hz: {progress}"
            );
            let expected = *reference.get_or_insert(input.zoom_level());
            assert!((input.zoom_level() - expected).abs() < 1e-6);
            advance_zoom(&mut input, MIN_ZOOM, 1.0);
            assert!(zoom_settled(&input));
            assert_eq!(input.zoom_level(), target);
        }
    }
}

#[test]
fn wheel_events_between_draws_only_move_for_their_own_elapsed_time() {
    use crate::ui::main_menu_dialogs::options::{
        WHEEL_ZOOM_SMOOTHNESS_DEFAULT, WHEEL_ZOOM_STEP_DEFAULT,
    };
    use crate::util::time::Duration;

    let start = Instant::now();
    let second = start + Duration::from_millis(30);
    let paint = start + Duration::from_micros(33_333);
    for lines in [1.0, -0.5] {
        let run = |poll_before_second| {
            let mut input = MatchInputState::new(Default::default());
            input.set_cursor_position(640., 100.);
            wheel_zoom_at(
                &mut input,
                1.,
                start,
                MIN_ZOOM,
                TEST_VIEWPORT_CENTRE,
                WHEEL_ZOOM_STEP_DEFAULT,
                WHEEL_ZOOM_SMOOTHNESS_DEFAULT,
                |_| {},
            );
            let poll = |input: &mut MatchInputState, time| {
                let seconds = input.zoom_mut().elapsed_at(Some(time));
                advance_zoom(input, MIN_ZOOM, seconds);
            };
            if poll_before_second {
                poll(&mut input, second);
            }
            input.set_cursor_position(220., 350.);
            wheel_zoom_at(
                &mut input,
                lines,
                second,
                MIN_ZOOM,
                TEST_VIEWPORT_CENTRE,
                WHEEL_ZOOM_STEP_DEFAULT,
                WHEEL_ZOOM_SMOOTHNESS_DEFAULT,
                |_| {},
            );
            poll(&mut input, paint);
            (input.zoom_level(), input.camera_x(), input.camera_y())
        };
        let batched = run(false);
        assert_eq!(batched, run(true));
        assert!((1.002..1.006).contains(&batched.0));
    }
}

#[test]
fn wheel_bursts_keep_momentum_but_the_first_reverse_click_changes_direction() {
    let step = wheel_zoom_step_factor(
        crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_STEP_DEFAULT,
    );
    for direction in [-1.0, 1.0] {
        let mut input = MatchInputState::new(Default::default());
        wheel_event(&mut input, direction);
        advance_zoom(&mut input, MIN_ZOOM, 0.040);
        let moving = input.zoom_level();
        let stamp = input.zoom_mut().last_update;
        wheel_event(&mut input, 9.0 * direction);
        assert_eq!(stamp, input.zoom_mut().last_update);
        let target = input.zoom_target();
        assert!((target - step.powf(10.0 * direction)).abs() < 1e-5);
        advance_zoom(&mut input, MIN_ZOOM, 0.001);
        let next = input.zoom_level();
        // Compare against starting from rest at the same scale and target:
        // retaining speed across additional clicks moves much farther in 1 ms.
        let mut from_rest = MatchInputState::new(Default::default());
        from_rest.set_zoom_immediate(moving);
        from_rest.set_zoom_target(target);
        advance_zoom(&mut from_rest, MIN_ZOOM, 0.001);
        let rest_delta = (from_rest.zoom_level() - moving) * direction;
        assert!((next - moving) * direction > rest_delta * 2.0);
        wheel_event(&mut input, -0.5 * direction);
        assert!((input.zoom_target() - next) * direction < 0.0);
        if direction > 0.0 {
            assert_eq!(input.zoom_anchor_screen(), TEST_VIEWPORT_CENTRE);
        } else {
            assert_eq!(
                input.zoom_anchor_screen(),
                [input.cursor_x(), input.cursor_y()]
            );
        }
        advance_zoom(&mut input, MIN_ZOOM, 0.008);
        assert!((input.zoom_level() - next) * direction < 0.0);
    }
}

#[test]
fn zoom_keeps_queued_pans_and_follows_a_new_view_center() {
    let mut input = MatchInputState::new(Default::default());
    input.set_cursor_position(581., 188.);
    wheel_event(&mut input, 2.);
    input.pending_camera_scroll_mut().request((21., 0.));
    advance_zoom(&mut input, MIN_ZOOM, 0.04);
    assert_eq!(input.pending_camera_scroll().world_pixels, (21., 0.));

    let focus = (5200., 4100.);
    let view = (901., 643.);
    center_view(&mut input, focus, view);
    assert!(input.pending_camera_scroll().is_idle());
    for seconds in [0.016, 0.06, 1.] {
        advance_zoom(&mut input, MIN_ZOOM, seconds);
        let center = tactical_camera_center(
            (input.camera_x(), input.camera_y()),
            view.0,
            view.1,
            input.zoom_level(),
        );
        assert!((center.0 - focus.0).abs() < 0.001 && (center.1 - focus.1).abs() < 0.001);
    }
    assert!(zoom_settled(&input));
}

#[test]
fn direct_zoom_and_tighter_limits_stop_the_spring_without_a_bounce() {
    let mut input = MatchInputState::new(Default::default());
    wheel_event(&mut input, -8.);
    advance_zoom(&mut input, MIN_ZOOM, 0.04);
    let floor = input.zoom_level() - 0.001;
    advance_zoom(&mut input, floor, 0.016);
    assert_eq!(input.zoom_level(), floor);
    assert!(zoom_settled(&input));
    wheel_event(&mut input, 2.);
    advance_zoom(&mut input, floor, 0.05);
    input.set_zoom_immediate(1.0);
    assert!(zoom_settled(&input));
    assert!(input.zoom_mut().last_update.is_none());

    let mut fresh = MatchInputState::new(Default::default());
    for view in [&mut input, &mut fresh] {
        wheel_event(view, 1.);
        advance_zoom(view, MIN_ZOOM, 0.0);
        assert_eq!(view.zoom_level(), 1.0);
        let seconds = view.zoom_mut().elapsed(ZoomClock::ExactStep);
        assert_eq!(seconds, 0.016);
        advance_zoom(view, MIN_ZOOM, seconds);
    }
    assert_eq!(input.zoom_level(), fresh.zoom_level());
    assert!((1.0010..1.0015).contains(&input.zoom_level()));
}

#[test]
fn repeated_scroll_at_the_roof_stays_still_and_reverses_immediately() {
    let mut input = MatchInputState::new(Default::default());
    input.set_cursor_position(440., 290.);
    let floor = whole_map_zoom((1200., 800.), (18000., 9700.));
    wheel_event(&mut input, -200.);
    for _ in 0..128 {
        advance_zoom(&mut input, floor, 0.016);
    }
    assert_eq!(input.zoom_level(), floor);
    let point = (input.camera_x(), input.camera_y());
    assert!(
        ((point.0 + TEST_VIEWPORT_CENTRE[0] / floor) - TEST_VIEWPORT_CENTRE[0]).abs() < 0.001
    );
    assert!(
        ((point.1 + TEST_VIEWPORT_CENTRE[1] / floor) - TEST_VIEWPORT_CENTRE[1]).abs() < 0.001
    );
    input.set_cursor_position(0., 0.);
    for _ in 0..30 {
        wheel_event(&mut input, -1.);
        advance_zoom(&mut input, floor, 0.016);
        assert_eq!((input.camera_x(), input.camera_y()), point);
        assert_eq!(input.zoom_target(), floor);
    }
    wheel_event(&mut input, 1.);
    advance_zoom(&mut input, floor, 0.016);
    assert!(input.zoom_level() > floor);
    let saved = PendingCameraScroll::default().saved_view((4000., 3000.), floor);
    restore_camera_input(&mut input, &saved, (1200, 800), true, 0.3);
    assert_eq!(input.zoom_target(), 0.3);
    assert_eq!(
        tactical_camera_center((input.camera_x(), input.camera_y()), 1200., 800., 0.3),
        (4000., 3000.)
    );
}

#[test]
fn right_stick_covers_the_same_distance_during_a_slow_frame() {
    let scroll = |times: &[u64]| {
        let mut clock = EdgeScrollState::default();
        clock.take_scroll_steps(0, true, false, false);
        let mut carry = (0.0, 0.0);
        times.iter().fold((0.0, 0.0), |total, &now| {
            let steps = clock.take_scroll_steps(now, true, false, false);
            let delta = stick_scroll_step((850.0, -425.0), steps, 1.0, 2.0, &mut carry);
            (total.0 + delta.0, total.1 + delta.1)
        })
    };
    let steady = scroll(&[16_000, 32_000, 48_000, 64_000, 80_000]);
    assert_eq!(steady, (34.0, -17.0));
    assert_eq!(scroll(&[80_000]), steady);
}

#[test]
fn a_light_right_stick_deflection_carries_subpixel_motion_until_release() {
    let mut carry = (0.0, 0.0);
    let motion = (50.0, -50.0);
    let mut step = |velocity| stick_scroll_step(velocity, ScrollSteps::Whole, 2.0, 1.0, &mut carry);
    assert_eq!(step(motion), (0.0, 0.0));
    assert_eq!(step((0.0, 0.0)), (0.0, 0.0));
    assert_eq!(step(motion), (0.0, 0.0));
    assert_eq!(step(motion), (1.0, -1.0));
}
