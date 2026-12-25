use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Recursion whose frames together take at least `depth` half-KiB.
#[cfg(not(target_arch = "wasm32"))]
fn nest(depth: usize) -> u8 {
    let frame = std::hint::black_box([depth as u8; 512]);
    if depth == 0 {
        return frame[0];
    }
    frame[511].wrapping_add(nest(depth - 1))
}

/// A worker of the game's pool is named and holds an item of over 3 MiB,
/// more than rayon's default 2 MiB stack.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_game_pool_worker_has_the_game_stack_and_a_name() {
    let pool = super::worker_pool()
        .num_threads(1)
        .build()
        .expect("a worker pool");
    let name = pool.install(|| {
        std::hint::black_box(nest(6 * 1024));
        std::thread::current().name().map(str::to_owned)
    });
    assert_eq!(name.as_deref(), Some("worker 0"));
}

/// Every helper answers as a serial loop does, from an empty list to one
/// handed out many indices at a time.
#[test]
fn results_keep_item_order() {
    for len in [0usize, 1, 2, 1000, 20_011] {
        let items: Vec<u64> = (0..len as u64).collect();
        let squares: Vec<u64> = items.iter().map(|item| item * item).collect();
        let picked: Vec<usize> = (0..len).filter(|index| index % 7 == 3).collect();
        assert_eq!(super::map(&items, |item| item * item), squares, "{len}");
        assert_eq!(
            super::map_with(&items, 2, |power, item| item.pow(*power)),
            squares
        );
        assert_eq!(super::select_indices(len, |index| index % 7 == 3), picked);
        assert_eq!(
            super::filter_map_indices(len, |index| (index % 7 == 3).then_some(index)),
            picked
        );
        let mut doubled = items.clone();
        super::for_each_mut(&mut doubled, |item| *item *= 2);
        assert!(
            doubled
                .iter()
                .copied()
                .eq(items.iter().map(|item| item * 2))
        );
        assert_eq!(super::any_index(len, |index| index + 1 == len), len > 0);
        assert!(!super::any_index(len, |index| index >= len));
        let (in_order, joined) = super::map_in_order_then_filter_map_indices(
            &items,
            |index, item| item * item + index as u64,
            len,
            |index| (index % 7 == 3).then_some(index),
        );
        assert!(
            in_order
                .into_iter()
                .eq(items.iter().map(|item| item * item + item))
        );
        assert_eq!(joined, picked);
    }
}

/// Off the pool the calling thread takes items itself. Every other
/// thread holds its first item until the caller has taken one, so a
/// caller that only waited would never be seen.
#[test]
fn the_calling_thread_takes_items_off_the_pool() {
    let caller = std::thread::current().id();
    let (took, gave_up) = (AtomicBool::new(false), AtomicBool::new(false));
    let item = || {
        if std::thread::current().id() == caller {
            return took.store(true, Ordering::Relaxed);
        }
        let waiting = Instant::now();
        while !took.load(Ordering::Relaxed) && !gave_up.load(Ordering::Relaxed) {
            if waiting.elapsed() > Duration::from_secs(5) {
                gave_up.store(true, Ordering::Relaxed);
            }
            std::thread::yield_now();
        }
    };
    let items = [0u8; 64];
    let check = |helper: &str, call: &dyn Fn()| {
        took.store(false, Ordering::Relaxed);
        call();
        assert!(took.load(Ordering::Relaxed), "{helper}");
    };
    check("map", &|| drop(super::map(&items, |_| item())));
    check("map_with", &|| {
        drop(super::map_with(&items, (), |(), _| item()));
    });
    check("filter_map_indices", &|| {
        drop(super::filter_map_indices(64, |_| Some(item())));
    });
    check("for_each_mut", &|| {
        super::for_each_mut(&mut [0u8; 64], |_| item());
    });
    check("any_index", &|| {
        let any = super::any_index(64, |_| {
            item();
            false
        });
        assert!(!any);
    });
    check("map_in_order_then_filter_map_indices", &|| {
        drop(super::map_in_order_then_filter_map_indices(
            &items[..8],
            |_, _| item(),
            64,
            |_| Some(item()),
        ));
    });
}

/// A joined call answers its indices while an item is still under way:
/// its one item waits for an index to be answered.
#[test]
fn joined_indices_do_not_wait_for_the_slowest_item() {
    let answered = AtomicBool::new(false);
    let (waited, indices) = super::map_in_order_then_filter_map_indices(
        &[()],
        |_, ()| {
            let waiting = Instant::now();
            while !answered.load(Ordering::Relaxed) && waiting.elapsed() < Duration::from_secs(5) {
                std::thread::yield_now();
            }
            answered.load(Ordering::Relaxed)
        },
        1000,
        |index| {
            answered.store(true, Ordering::Relaxed);
            (index % 2 == 0).then_some(index)
        },
    );
    assert_eq!(waited, [true]);
    assert!(indices.into_iter().eq((0..1000).step_by(2)));
}

/// A call made inside another's item answers as it does alone, whether
/// the item runs on the calling thread, which then takes the inner
/// call's items alone, or on a worker, where rayon splits them.
#[test]
fn nested_calls_answer_as_serial_ones() {
    let rows: Vec<u64> = (0..300).collect();
    let sums = super::map(&rows, |&row| {
        let inner: Vec<u64> = (0..row).collect();
        let tripled = super::map_with(&inner, 3, |times, item| item * *times);
        tripled.iter().sum::<u64>()
    });
    let serial = rows.iter().map(|row| 3 * row * row.saturating_sub(1) / 2);
    assert!(sums.into_iter().eq(serial));
}

#[test]
#[should_panic(expected = "item 7")]
fn an_items_panic_resumes_on_the_caller() {
    super::filter_map_indices(64, |index| {
        assert_ne!(index, 7, "item 7");
        Some(index)
    });
}

#[test]
fn alongside_runs_here_on_the_caller_and_waits_for_the_pooled_work() {
    let items: Vec<u64> = (0..1000).collect();
    let (sum, thread) = super::alongside(
        || super::map(&items, |item| item * 3).iter().sum::<u64>(),
        || std::rc::Rc::new(std::thread::current().id()),
    );
    assert_eq!((*thread, sum), (std::thread::current().id(), 3 * 499_500));
    // On a one-thread pool's own worker, the caller runs the pooled work.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("a worker pool");
    assert_eq!(pool.install(|| super::alongside(|| 7, || 23)), (7, 23));
}

/// Set in [`a_one_worker_pools_work_stays_on_the_caller`]'s child.
#[cfg(not(target_arch = "wasm32"))]
const ONE_WORKER_CHILD: &str = "VERA20K_ONE_WORKER_POOL_CHILD";

/// Beside a one-worker pool the calling thread does every helper's work
/// and drops in place, so the worker is never woken. The global pool's
/// size is fixed when it starts, so a child process starts it with one
/// worker.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_one_worker_pools_work_stays_on_the_caller() {
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "sim::parallel::tests::one_worker_pool_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("RAYON_NUM_THREADS", "1")
        .env(ONE_WORKER_CHILD, "1")
        .output()
        .expect("the child test runs");
    assert!(output.status.success(), "{output:?}");
    let done = format!("{ONE_WORKER_CHILD}=done");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(&done),
        "{output:?}"
    );
}

/// [`a_one_worker_pools_work_stays_on_the_caller`]'s child. Each item
/// lasts long enough for an enlisted worker to arrive and take some.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn one_worker_pool_child() {
    use std::sync::{Arc, Mutex};
    use std::thread::ThreadId;

    if std::env::var_os(ONE_WORKER_CHILD).is_none() {
        return;
    }
    assert_eq!(rayon::current_num_threads(), 1);
    let caller = std::thread::current().id();
    let elsewhere = Mutex::new(Vec::new());
    let item = || {
        if std::thread::current().id() != caller {
            elsewhere.lock().unwrap().push(std::thread::current().id());
        }
        std::thread::sleep(Duration::from_micros(200));
    };
    let items = [0u8; 32];
    drop(super::map(&items, |_| item()));
    drop(super::map_with(&items, (), |(), _| item()));
    drop(super::filter_map_indices(32, |_| Some(item())));
    super::for_each_mut(&mut [0u8; 32], |_| item());
    assert!(!super::any_index(32, |_| {
        item();
        false
    }));
    drop(super::map_in_order_then_filter_map_indices(
        &items[..8],
        |_, _| item(),
        32,
        |_| Some(item()),
    ));
    super::alongside(item, || ());

    struct Dropped(Arc<Mutex<Option<ThreadId>>>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = Some(std::thread::current().id());
        }
    }
    let dropped_on = Arc::new(Mutex::new(None));
    super::drop_on_pool(Dropped(Arc::clone(&dropped_on)));

    let elsewhere = elsewhere.into_inner().unwrap();
    assert!(elsewhere.is_empty(), "items ran on {elsewhere:?}");
    assert_eq!(*dropped_on.lock().unwrap(), Some(caller));
    println!("{ONE_WORKER_CHILD}=done");
}

#[test]
fn map_drops_completed_answers_on_panic() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    struct Counted(Arc<AtomicUsize>);
    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let created = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let created_c = Arc::clone(&created);
    let dropped_c = Arc::clone(&dropped);
    let res = std::panic::catch_unwind(move || {
        super::map_indices(256, |idx| {
            assert_ne!(idx, 123, "boom 123");
            created_c.fetch_add(1, Ordering::SeqCst);
            Counted(Arc::clone(&dropped_c))
        });
    });
    assert!(res.is_err());
    assert_eq!(
        created.load(Ordering::SeqCst),
        dropped.load(Ordering::SeqCst),
        "every initialized element must be dropped exactly once on panic"
    );
}

#[test]
fn joined_maps_and_worker_scratch_drop_cleanly_across_modes() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    struct ZstDrop(Arc<AtomicUsize>);
    impl Drop for ZstDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    // 1. Asymmetric empties and map_indices ordering.
    let (a_empty, b_full) = super::map_in_order_then_filter_map_indices::<u8, u8, usize>(
        &[],
        |_, &x| x,
        32,
        |i| (i % 3 == 0).then_some(i),
    );
    assert!(a_empty.is_empty());
    assert!(b_full.into_iter().eq((0..32).step_by(3)));

    let items: Vec<usize> = (0..24).collect();
    let (a_full, b_empty) =
        super::map_in_order_then_filter_map_indices(&items, |i, &v| i + v, 0, |_| None::<u8>);
    assert!(a_full.into_iter().eq((0..24).map(|i| i * 2)));
    assert!(b_empty.is_empty());

    let idx_out = super::map_indices(64, |i| i * 5);
    assert!(idx_out.into_iter().eq((0..64).map(|i| i * 5)));

    // 2. ZST with Drop via map_indices (normal completion + panic).
    let zst_drops = Arc::new(AtomicUsize::new(0));
    let zst_c = Arc::clone(&zst_drops);
    let zsts = super::map_indices(40, |_| ZstDrop(Arc::clone(&zst_c)));
    drop(zsts);
    assert_eq!(zst_drops.load(Ordering::SeqCst), 40);

    // 3. Panic in `pick` after the first answers, both off-pool and on-pool.
    for on_pool in [false, true] {
        let created = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let created_c = Arc::clone(&created);
        let dropped_c = Arc::clone(&dropped);
        let run = move || {
            let items: Vec<usize> = (0..16).collect();
            let _ = super::map_in_order_then_filter_map_indices(
                &items,
                |_, _| {
                    created_c.fetch_add(1, Ordering::SeqCst);
                    ZstDrop(Arc::clone(&dropped_c))
                },
                64,
                |i| {
                    assert_ne!(i, 37, "pick boom");
                    Some(i)
                },
            );
        };
        let res = if on_pool {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .expect("pool");
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pool.install(run)))
        } else {
            std::panic::catch_unwind(run)
        };
        assert!(res.is_err());
        assert_eq!(
            created.load(Ordering::SeqCst),
            dropped.load(Ordering::SeqCst),
            "on_pool={on_pool}: all completed answers must drop on pick panic"
        );
    }

    // 4. `map_indices_with_worker_init` supports `!Send` per-worker state,
    // empty inputs, exact index order, and panic drop safety.
    assert!(
        super::map_indices_with_worker_init(0, || std::rc::Rc::new(0usize), |_, i| i).is_empty()
    );
    let ordered =
        super::map_indices_with_worker_init(128, || std::rc::Rc::new(7usize), |rc, i| i * 3 + **rc);
    assert!(ordered.into_iter().eq((0..128).map(|i| i * 3 + 7)));

    for on_pool in [false, true] {
        let created = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let created_c = Arc::clone(&created);
        let dropped_c = Arc::clone(&dropped);
        let run = move || {
            let _ = super::map_indices_with_worker_init(
                64,
                || std::rc::Rc::new(1usize),
                |_, i| {
                    assert_ne!(i, 19, "worker_init boom");
                    created_c.fetch_add(1, Ordering::SeqCst);
                    ZstDrop(Arc::clone(&dropped_c))
                },
            );
        };
        let res = if on_pool {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .expect("pool");
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pool.install(run)))
        } else {
            std::panic::catch_unwind(run)
        };
        assert!(res.is_err());
        assert_eq!(
            created.load(Ordering::SeqCst),
            dropped.load(Ordering::SeqCst),
            "on_pool={on_pool}: all initialized items must drop on panic"
        );
    }

    // 5. `map_in_order_then_for_each_mut`: empty/asymmetric cases, in-place
    // mutation off-pool and on-pool, and panic cleanup of `out_a`.
    let mut empty_out: Vec<usize> = Vec::new();
    assert!(
        super::map_in_order_then_for_each_mut::<u8, u8, usize>(
            &[],
            |_, &x| x,
            &mut empty_out,
            |_| panic!("empty outputs must not execute"),
        )
        .is_empty()
    );
    let mut out_only: Vec<usize> = (0..32).collect();
    assert!(
        super::map_in_order_then_for_each_mut::<u8, u8, usize>(
            &[],
            |_, &x| x,
            &mut out_only,
            |slot| *slot = *slot * 4 + 3,
        )
        .is_empty()
    );
    assert!(out_only.into_iter().eq((0..32).map(|i| i * 4 + 3)));

    for on_pool in [false, true] {
        let run = || {
            let items: Vec<usize> = (0..20).collect();
            let mut slots: Vec<usize> = (0..64).collect();
            let a = super::map_in_order_then_for_each_mut(
                &items,
                |i, &v| i * 10 + v,
                &mut slots,
                |slot| *slot = *slot * 2 + 1,
            );
            assert!(a.into_iter().eq((0..20).map(|i| i * 11)));
            assert!(slots.into_iter().eq((0..64).map(|i| i * 2 + 1)));
        };
        if on_pool {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .expect("pool");
            pool.install(run);
        } else {
            run();
        }
    }
}

#[test]
fn parallel_digests_match_serial_ones() {
    use crate::util::state_hasher::StateHasher;
    use std::hash::{Hash, Hasher};

    let items: Vec<(u64, Vec<u8>)> = (0..1000)
        .map(|n| (n, vec![n as u8; n as usize % 70]))
        .collect();
    let digest = |item: &(u64, Vec<u8>)| {
        let mut h = StateHasher::new();
        item.hash(&mut h);
        h.finish()
    };
    let parallel = super::map(&items, digest);
    assert!(parallel.into_iter().eq(items.iter().map(digest)));
}
