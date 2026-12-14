//! Appendix 1.1 `random`: a draw in `[lo, hi]` from a module's stream.

use crate::sim::rng::SimRng;

/// The widest span below which `random` is the native ranged draw.
const NATIVE_SPANS: u32 = 0x7FFF_FFFF;

/// A draw in `[lo, hi]` from `rng`, every value of the interval reachable.
///
/// A span below `0x7FFF_FFFF` is the native `Random__RandomRanged`
/// ([`SimRng::next_range_i32_inclusive`]): the same value from the same
/// draws. For a wider span that draw returns `lo + 0x80000000` without
/// drawing, outside the interval: natively the span `0x7FFF_FFFF` returns
/// that value too and a wider span never ends. So a wider span here
/// rejection-samples itself under the same mask rule, which keeps each raw
/// draw with odds of at least one half.
pub(super) fn module_random(rng: &mut SimRng, lo: i32, hi: i32) -> i32 {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let span = hi.wrapping_sub(lo) as u32;
    if span < NATIVE_SPANS {
        return rng.next_range_i32_inclusive(lo, hi);
    }
    let mask = u32::MAX >> span.leading_zeros();
    loop {
        let sample = rng.next_u32() & mask;
        if sample <= span {
            return lo.wrapping_add(sample as i32);
        }
    }
}

#[cfg(all(test, tests_sim_ext))]
mod tests {
    use super::*;

    /// A stream whose next raw draws are `draws`, with its starting state.
    fn scripted(draws: &[u32]) -> (SimRng, u64) {
        let rng = SimRng::with_next_draws_for_test(draws);
        let state = rng.state();
        (rng, state)
    }

    /// The state of `rng` after `n` more raw draws.
    fn after_draws(mut rng: SimRng, n: usize) -> u64 {
        for _ in 0..n {
            rng.next_u32();
        }
        rng.state()
    }

    /// The native ranged draw keeps its stand-in for the span `0x7FFF_FFFF`:
    /// `pick = span + 1` overflows to `i32::MIN`, so the native skips its loop
    /// and returns `lo + 0x80000000` without a draw (`0x65C824..0x65C82B`).
    /// `random` must not inherit it, but the native path must not change.
    #[test]
    fn the_native_ranged_draw_keeps_its_overflow_stand_in() {
        let (mut rng, start) = scripted(&[0xFFFF_FFFF]);
        assert_eq!(rng.next_range_i32_inclusive(0, i32::MAX), i32::MIN);
        assert_eq!(rng.state(), start, "no draw");
    }

    #[test]
    fn the_span_0x7fffffff_draws_its_top_value() {
        let (mut rng, start) = scripted(&[0xFFFF_FFFF]);
        let after_one = after_draws(rng.clone(), 1);
        assert_ne!(after_one, start);
        assert_eq!(module_random(&mut rng, 0, i32::MAX), i32::MAX);
        assert_eq!(rng.state(), after_one, "one draw");
    }

    #[test]
    fn spans_of_2_pow_31_and_more_draw_inside_the_interval() {
        // The whole i32 range keeps every draw.
        let (mut rng, _) = scripted(&[0x8000_0001]);
        let after_one = after_draws(rng.clone(), 1);
        assert_eq!(module_random(&mut rng, i32::MIN, i32::MAX), 1);
        assert_eq!(rng.state(), after_one, "one draw");
        // The span 0x80000001 draws again past its top.
        let (mut rng, _) = scripted(&[0xFFFF_FFFF, 0x8000_0001]);
        let after_two = after_draws(rng.clone(), 2);
        assert_eq!(module_random(&mut rng, -2, i32::MAX), i32::MAX);
        assert_eq!(rng.state(), after_two, "one rejected draw, one kept");
    }

    #[test]
    fn narrower_spans_are_the_native_ranged_draw() {
        let cases = [
            (0, 4),
            (-5, 5),
            (0, 99),
            (1, i32::MAX),
            (0, 0x7FFF_FFFE),
            (7, 7),
        ];
        for seed in [1, 0x1269, 0xDEAD_BEEF] {
            for &(lo, hi) in &cases {
                let mut ours = SimRng::new(seed);
                let mut native = ours.clone();
                for _ in 0..64 {
                    assert_eq!(
                        module_random(&mut ours, lo, hi),
                        native.next_range_i32_inclusive(lo, hi),
                        "({lo}, {hi}) seed {seed:#x}"
                    );
                    assert_eq!(ours.state(), native.state(), "({lo}, {hi}) seed {seed:#x}");
                }
            }
        }
    }
}
