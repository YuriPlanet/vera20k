pub(crate) fn pinch_step(previous: f64, current: f64, scale: f64) -> (f64, Option<f32>) {
    let minimum = 16.0 * scale;
    if previous < minimum || current < minimum {
        // Two fingers crossing must not divide by their near-zero separation.
        return (current, None);
    }
    let factor = current / previous;
    if (factor - 1.0).abs() < 0.025 {
        // Accumulate small moves instead of making a resting hand jitter.
        return (previous, None);
    }
    (current, Some(factor.clamp(0.8, 1.25) as f32))
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::pinch_step;

    #[test]
    fn tiny_movements_accumulate_before_zooming() {
        let (span, first) = pinch_step(100.0, 102.0, 1.0);
        assert_eq!(first, None);
        assert_eq!(pinch_step(span, 105.0, 1.0), (105.0, Some(1.05)));
    }

    #[test]
    fn close_fingers_reset_the_reference_without_a_zoom_jump() {
        assert_eq!(pinch_step(100.0, 14.0, 1.0), (14.0, None));
        assert_eq!(pinch_step(14.0, 70.0, 1.0), (70.0, None));
    }
}
