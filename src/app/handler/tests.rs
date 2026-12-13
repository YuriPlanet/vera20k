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
