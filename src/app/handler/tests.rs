use super::*;

#[test]
fn deferred_capture_clears_render_delay_for_the_next_event_loop_pass() {
    let deadline = Instant::now() + std::time::Duration::from_millis(8);
    let mut not_before = Some(deadline);
    assert!(!capture_render_continues(
        &mut not_before,
        FrameRenderOutcome::Unavailable
    ));
    assert_eq!(not_before, Some(deadline));
    assert!(capture_render_continues(
        &mut not_before,
        FrameRenderOutcome::Deferred
    ));
    assert_eq!(not_before, None);
    assert!(!capture_render_continues(
        &mut not_before,
        FrameRenderOutcome::Presented
    ));
}

#[test]
fn capture_render_deadline_survives_early_service_wakes_and_admits_when_due() {
    use std::time::Duration;

    let mut app = App::default();
    let rendered_at = Instant::now();
    assert_eq!(app.capture_render_wait_until(rendered_at, None), None);

    let deadline = rendered_at + Duration::from_millis(8);
    app.capture_render_not_before = Some(deadline);
    let service = rendered_at + Duration::from_millis(1);
    assert_eq!(
        app.capture_render_wait_until(rendered_at, Some(service)),
        Some(service)
    );
    assert_eq!(app.capture_render_wait_until(service, None), Some(deadline));
    assert_eq!(app.capture_render_not_before, Some(deadline));
    assert_eq!(app.capture_render_wait_until(deadline, None), None);
    assert_eq!(
        app.capture_render_wait_until(deadline + Duration::from_secs(1), None),
        None
    );
}

#[test]
fn wheel_scroll_normalizes_pixel_deltas_by_scale_factor_and_caps_zoom_bursts() {
    use winit::dpi::PhysicalPosition;

    // Discrete mouse wheel: 1 notch is 1.0 for both UI and zoom; OS acceleration
    // spikes are capped for battlefield zoom.
    let click = WheelScroll::from_delta(MouseScrollDelta::LineDelta(0.0, 1.0), 2.0);
    assert_eq!(click.ui_lines, 1.0);
    assert_eq!(click.zoom_lines, 1.0);

    let burst = WheelScroll::from_delta(MouseScrollDelta::LineDelta(0.0, -8.0), 2.0);
    assert_eq!(burst.ui_lines, -8.0);
    assert_eq!(burst.zoom_lines, -3.0);
    let pos_burst = WheelScroll::from_delta(MouseScrollDelta::LineDelta(0.0, 9.0), 1.0);
    assert_eq!(pos_burst.ui_lines, 9.0);
    assert_eq!(pos_burst.zoom_lines, 3.0);

    // PixelDelta arrives in physical pixels (logical * scale_factor). A 100-px
    // logical browser wheel tick equals 1.0 zoom notch at both 1x and 2x DPI
    // and fractional DPI scales.
    let web_1x = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 100.0)),
        1.0,
    );
    let web_125x = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 125.0)),
        1.25,
    );
    let web_15x = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 150.0)),
        1.5,
    );
    let web_2x = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 200.0)),
        2.0,
    );
    assert_eq!(web_1x, web_125x);
    assert_eq!(web_1x, web_15x);
    assert_eq!(web_1x, web_2x);
    assert!((web_2x.zoom_lines - 1.0).abs() < 1e-6);
    assert_eq!(web_2x.ui_lines, 3.0);

    // Large PixelDelta bursts clamp both UI and zoom lines to ±3.0.
    let px_burst_up = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 1000.0)),
        2.0,
    );
    assert_eq!(px_burst_up, WheelScroll { ui_lines: 3.0, zoom_lines: 3.0 });
    let px_burst_down = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -1000.0)),
        2.0,
    );
    assert_eq!(px_burst_down, WheelScroll { ui_lines: -3.0, zoom_lines: -3.0 });

    // A gentle 15-logical-pixel trackpad brush on a 2x Retina display produces
    // 0.15 zoom notches (~0.6% zoom at the default 4% step) and 0.5 UI lines.
    let gentle = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 30.0)),
        2.0,
    );
    assert!((gentle.zoom_lines - 0.15).abs() < 1e-6);
    assert!((gentle.ui_lines - 0.5).abs() < 1e-6);

    // Horizontal-only and zero wheel events produce zero vertical lines.
    for delta in [
        MouseScrollDelta::LineDelta(4.0, 0.0),
        MouseScrollDelta::LineDelta(0.0, -0.0),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(50.0, 0.0)),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -0.0)),
    ] {
        let zero = WheelScroll::from_delta(delta, 2.0);
        assert_eq!(zero.ui_lines, 0.0);
        assert_eq!(zero.zoom_lines, 0.0);
    }

    // Non-finite inputs, f32-overflowing PixelDelta, and invalid scale factors fail safe.
    for delta in [
        MouseScrollDelta::LineDelta(0.0, f32::NAN),
        MouseScrollDelta::LineDelta(0.0, f32::INFINITY),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, f64::NAN)),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, f64::INFINITY)),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, f64::NEG_INFINITY)),
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, f64::MAX)),
    ] {
        assert_eq!(
            WheelScroll::from_delta(delta, 2.0),
            WheelScroll { ui_lines: 0.0, zoom_lines: 0.0 }
        );
    }
    for bad_scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let fallback = WheelScroll::from_delta(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -100.0)),
            bad_scale,
        );
        assert!((fallback.zoom_lines + 1.0).abs() < 1e-6);
        assert_eq!(fallback.ui_lines, -3.0);
    }
    let overflow_scale = WheelScroll::from_delta(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 100.0)),
        1e-320,
    );
    assert_eq!(overflow_scale, WheelScroll { ui_lines: 0.0, zoom_lines: 0.0 });
}

#[test]
fn sealed_capture_window_input_classification_preserves_splash_and_file_drop_policy() {
    use std::path::PathBuf;
    use winit::event::{Ime, Modifiers, WindowEvent};

    let player_events = [
        WindowEvent::ModifiersChanged(Modifiers::default()),
        WindowEvent::Ime(Ime::Enabled),
    ];
    for event in &player_events {
        assert!(window_events::is_splash_suppressed_input(event));
        assert!(window_events::is_sealed_capture_input(event));
    }

    let file_drop_events = [
        WindowEvent::DroppedFile(PathBuf::from("map.mpr")),
        WindowEvent::HoveredFile(PathBuf::from("map.mpr")),
        WindowEvent::HoveredFileCancelled,
    ];
    for event in &file_drop_events {
        assert!(!window_events::is_splash_suppressed_input(event));
        assert!(window_events::is_sealed_capture_input(event));
    }

    let lifecycle_events = [
        WindowEvent::CloseRequested,
        WindowEvent::Focused(true),
        WindowEvent::Focused(false),
        WindowEvent::RedrawRequested,
        WindowEvent::Resized(winit::dpi::PhysicalSize::new(800, 600)),
    ];
    for event in &lifecycle_events {
        assert!(!window_events::is_splash_suppressed_input(event));
        assert!(!window_events::is_sealed_capture_input(event));
    }
}
