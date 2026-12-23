//! `random` on a retail map: a map module's draws over `[0, i32::MAX]` and
//! over the whole `i32` range land inside their intervals and vary, a
//! narrow draw stays in its own, two runs hash alike, and the native stream
//! moves as without the module.

use super::tests::scenario;
use super::{ExtModulesSlotExt, ModuleSource, SimExtModulesExt};
use crate::headless_scenario::HeadlessScenario;

/// Frames that draw; the module stops drawing after them.
const DRAWS: usize = 32;
/// Where the module keeps the draws of `random(0, i32::MAX)`,
/// `random(i32::MIN, i32::MAX)` and `random(0, 999)`.
const HALF: usize = 1024;
const FULL: usize = 2048;
const NARROW: usize = 3072;

/// Each of its first [`DRAWS`] frames draws once from each interval into its
/// array, counts the frames at 0 and ORs the statuses into 4.
fn drawing_module() -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "random" (func $random (param i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func $draw (param $lo i32) (param $hi i32) (param $out i32)
    (i32.store (i32.const 4)
      (i32.or (i32.load (i32.const 4))
        (call $random (local.get $lo) (local.get $hi) (local.get $out)))))
  (func (export "on_frame") (local $at i32)
    (if (i32.ge_u (i32.load (i32.const 0)) (i32.const {DRAWS})) (then (return)))
    (local.set $at (i32.shl (i32.load (i32.const 0)) (i32.const 2)))
    (call $draw (i32.const 0) (i32.const 2147483647)
      (i32.add (i32.const {HALF}) (local.get $at)))
    (call $draw (i32.const -2147483648) (i32.const 2147483647)
      (i32.add (i32.const {FULL}) (local.get $at)))
    (call $draw (i32.const 0) (i32.const 999)
      (i32.add (i32.const {NARROW}) (local.get $at)))
    (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#
    ))
    .expect("test module parses")
}

fn draws(scene: &HeadlessScenario, at: usize) -> Vec<i32> {
    let memory = scene.sim().ext_modules().slot_memory_for_test(0);
    memory[at..at + DRAWS * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| i32::from_le_bytes(*b))
        .collect()
}

fn varies(values: &[i32]) -> bool {
    values.windows(2).any(|w| w[0] != w[1])
}

#[test]
fn a_map_module_draws_wide_random_spans_inside_them() {
    let Some(mut plain) = scenario() else { return };
    let module = drawing_module();
    let mut runs = [
        scenario().expect("second load"),
        scenario().expect("third load"),
    ];
    for run in &mut runs {
        run.runtime
            .simulation
            .install_ext_module(&run.runtime.resources.rules, ModuleSource::Map, &module)
            .expect("module installs");
    }
    for _ in 0..DRAWS + 2 {
        plain.tick();
        for run in &mut runs {
            run.tick();
        }
        assert_eq!(runs[0].sim().state_hash(), runs[1].sim().state_hash());
    }
    let scene = &runs[0];
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    let memory = scene.sim().ext_modules().slot_memory_for_test(0);
    assert_eq!(&memory[0..4], &(DRAWS as i32).to_le_bytes(), "frames drawn");
    assert_eq!(&memory[4..8], &[0; 4], "every draw answers Ok");

    let half = draws(scene, HALF);
    assert!(half.iter().all(|&d| d >= 0), "{half:?}");
    assert!(varies(&half), "{half:?}");
    let full = draws(scene, FULL);
    assert!(varies(&full), "{full:?}");
    assert!(
        full.iter().any(|&d| d < 0) && full.iter().any(|&d| d >= 0),
        "{full:?}"
    );
    let narrow = draws(scene, NARROW);
    assert!(narrow.iter().all(|d| (0..=999).contains(d)), "{narrow:?}");
    assert!(varies(&narrow), "{narrow:?}");

    // The module's own stream leaves the native one alone.
    assert_eq!(
        plain.sim().scenario_rng().state(),
        scene.sim().scenario_rng().state()
    );
}
