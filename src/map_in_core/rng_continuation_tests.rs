//! The tests of `rng_continuation` that hand the map generator's RNG to the
//! simulation's (moved from its `tests` module, which the map crate cannot
//! build).

use crate::map::rmg::RmgRng;
use crate::rng_continuation::MapGenRngContinuation;
use crate::sim::rng::SimRng;

#[test]
fn post_generation_cursor_transfers_full_state_across_cursor_wraps() {
    for seed in [0, u16::MAX] {
        for prefix_draws in [0, 249, 250, 353] {
            let mut generated = RmgRng::new(seed);
            for _ in 0..prefix_draws {
                let _ = generated.next_u32();
            }
            let mut expected = generated.clone();
            let continuation: MapGenRngContinuation = generated.into_continuation();
            let mut live = SimRng::from_mapgen_continuation(continuation);

            for draw in 0..500 {
                assert_eq!(
                    live.next_u32(),
                    expected.next_u32(),
                    "seed {seed}, prefix {prefix_draws}, continuation draw {draw}"
                );
            }
        }
    }
}
