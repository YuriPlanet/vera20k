//! Order-preserving work over rayon's persistent worker pool. Each result
//! depends on its item alone, so the output never depends on the thread
//! count or on scheduling. Work run [`alongside`] the caller and the caller
//! must only read what they share: the borrow checker rules out a shared
//! `&mut`, not interior mutability such as the shared cell dummy's
//! coordinate. The pool's threads persist, so their thread-local scratch (the
//! path search workspaces) stays allocated between frames.
//!
//! The simulation runs on a thread outside the pool, which rayon would put
//! to sleep until the workers had answered. Called from such a thread, a
//! helper takes items there too ([`side_by_side`]): the caller and the
//! workers it enlists each pull the next indices from a shared counter until
//! none is left, and the caller then waits only for the items still under
//! way. Answers go back in index order, so nothing depends on which thread
//! took an item or on how many threads there were. An item may therefore run
//! on the calling thread: it must not need a thread-local the caller holds
//! borrowed. Called on a worker, a helper leaves the splitting to rayon,
//! whose waiting workers take other work already.

use std::cell::Cell;
use std::mem::{ManuallyDrop, MaybeUninit};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

use rayon::prelude::*;

/// Raw pointer to a pre-allocated `Vec<MaybeUninit<R>>` shared across workers
/// that each write strictly disjoint index ranges handed out by `Takes`.
struct DenseOutPtr<R>(*mut MaybeUninit<R>);

// SAFETY: Workers write strictly disjoint index ranges from an atomic counter;
// each index is written at most once and read only after all workers join.
unsafe impl<R: Send> Sync for DenseOutPtr<R> {}
// SAFETY: Same disjoint-range write invariant as `Sync`.
unsafe impl<R: Send> Send for DenseOutPtr<R> {}

impl<R> Clone for DenseOutPtr<R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R> Copy for DenseOutPtr<R> {}

/// Per-worker drop guard owning the initialized index ranges written by one
/// worker into a [`DenseOutPtr`]. If any worker panics before the parallel
/// call completes, every `WorkerWritten` drops its own initialized slots
/// before the backing `Vec<MaybeUninit<R>>` is freed. On normal completion
/// the caller disarms every guard before converting the `Vec` to `Vec<R>`.
struct WorkerWritten<R> {
    ptr: DenseOutPtr<R>,
    ranges: Vec<Range<usize>>,
    active: Range<usize>,
    armed: bool,
}

impl<R> WorkerWritten<R> {
    fn new(ptr: DenseOutPtr<R>) -> Self {
        Self {
            ptr,
            ranges: Vec::new(),
            active: 0..0,
            armed: true,
        }
    }

    #[inline]
    fn begin_range(&mut self, start: usize) {
        self.active = start..start;
    }

    #[inline]
    fn write(&mut self, index: usize, value: R) {
        debug_assert_eq!(index, self.active.end);
        // SAFETY: `index` lies inside this worker's exclusively claimed
        // `Takes` range, strictly within the pre-allocated output `Vec`.
        unsafe {
            (*self.ptr.0.add(index)).write(value);
        }
        self.active.end = index + 1;
    }

    #[inline]
    fn finish_range(&mut self) {
        if !self.active.is_empty() {
            self.ranges.push(self.active.clone());
            self.active = 0..0;
        }
    }
}

impl<R> Drop for WorkerWritten<R> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if !self.active.is_empty() {
            for index in self.active.clone() {
                // SAFETY: Every slot in `self.active` was initialized by this
                // worker and ownership was not transferred to the output Vec.
                unsafe {
                    (*self.ptr.0.add(index)).assume_init_drop();
                }
            }
        }
        for range in &self.ranges {
            for index in range.clone() {
                // SAFETY: Every slot in `self.ranges` was initialized by this
                // worker and ownership was not transferred to the output Vec.
                unsafe {
                    (*self.ptr.0.add(index)).assume_init_drop();
                }
            }
        }
    }
}

/// Convert a fully initialized `Vec<MaybeUninit<R>>` into `Vec<R>` after
/// disarming every worker's [`WorkerWritten`] guard.
fn finalize_dense_out<R>(
    out: Vec<MaybeUninit<R>>,
    mut written: Vec<WorkerWritten<R>>,
) -> Vec<R> {
    #[cfg(debug_assertions)]
    {
        let total: usize = written
            .iter()
            .map(|w| w.ranges.iter().map(ExactSizeIterator::len).sum::<usize>())
            .sum();
        debug_assert_eq!(total, out.len(), "dense parallel output missed an element");
    }
    for guard in &mut written {
        guard.armed = false;
    }
    drop(written);
    let mut out = ManuallyDrop::new(out);
    let (ptr, len, cap) = (out.as_mut_ptr(), out.len(), out.capacity());
    // SAFETY: Every index in `0..len` was written exactly once before all
    // workers joined, `MaybeUninit<R>` has identical layout to `R`, and
    // `ManuallyDrop` prevents double-freeing `out`.
    unsafe { Vec::from_raw_parts(ptr.cast::<R>(), len, cap) }
}

/// `work` over every item, results in item order. Threads take the items a
/// few at a time, so slower cores (efficiency cores, a busy host) take fewer.
/// A worker's panic resumes on the caller.
pub fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if caller_takes() {
        return pulled_dense(Takes::chunked(items.len()), (), |(), index| {
            work(&items[index])
        });
    }
    // A shared reference to a `Sync` closure is `Send`.
    items.par_iter().map(&work).collect()
}

/// Shared implementation for running `items` one-by-one in order followed by
/// chunked tail ranges `0..tail_len` across the same worker pool.
fn run_in_order_then<T: Sync, A: Send, W: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    tail_len: usize,
    init_tail: impl Fn() -> W + Sync,
    on_tail: impl Fn(&mut W, Range<usize>) + Sync,
) -> (Vec<A>, Vec<W>) {
    let item_count = items.len();
    let takes = Takes::one_by_one(item_count).then_chunked(tail_len);
    let next = AtomicUsize::new(0);
    let mut out_a: Vec<MaybeUninit<A>> = Vec::with_capacity(item_count);
    // SAFETY: `MaybeUninit<A>` requires no initialization.
    unsafe {
        out_a.set_len(item_count);
    }
    let out_a_ptr = DenseOutPtr(out_a.as_mut_ptr());
    let pull = |(): &mut ()| {
        let mut written_a = WorkerWritten::new(out_a_ptr);
        let mut tail = init_tail();
        while let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) {
            if range.start < item_count {
                written_a.begin_range(range.start);
                for index in range {
                    written_a.write(index, work(index, &items[index]));
                }
                written_a.finish_range();
            } else {
                let start = range.start - item_count;
                let end = range.end - item_count;
                on_tail(&mut tail, start..end);
            }
        }
        (written_a, tail)
    };
    let pairs: Vec<(WorkerWritten<A>, W)> = if caller_takes() {
        side_by_side(
            takes.count(),
            (),
            || takes.left_from(next.load(Ordering::Relaxed)),
            pull,
        )
    } else {
        (0..rayon::current_num_threads().min(takes.count()))
            .into_par_iter()
            .with_max_len(1)
            .map_with((), |scratch, _| pull(scratch))
            .collect()
    };
    let mut all_a = Vec::with_capacity(pairs.len());
    let mut all_w = Vec::with_capacity(pairs.len());
    for (a, w) in pairs {
        all_a.push(a);
        all_w.push(w);
    }
    (finalize_dense_out(out_a, all_a), all_w)
}

/// [`map`] that starts the items in slice order, each on the next free
/// thread, and [`filter_map_indices`] below `len`, as one body of work
/// answered as each would answer alone: every thread starts on the items
/// and goes on to the indices once no item is left. Starting the costliest
/// items first keeps the slowest from running alone at the end, the indices
/// do not wait for it, and a thread whose items were short is not idle while
/// another's is long. `work` also gets the item's index.
pub fn map_in_order_then_filter_map_indices<T: Sync, A: Send, B: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    len: usize,
    pick: impl Fn(usize) -> Option<B> + Sync,
) -> (Vec<A>, Vec<B>) {
    let worker_est = (rayon::current_num_threads() + 1).max(1);
    let index_cap = (len / (worker_est * 4)).min(512);
    let (out_a, taken) = run_in_order_then(
        items,
        work,
        len,
        || Taken {
            answers: Vec::with_capacity(index_cap),
            takes: Vec::new(),
        },
        |taken_b, range| {
            let start = range.start;
            let before = taken_b.answers.len();
            for index in range {
                if let Some(val) = pick(index) {
                    taken_b.answers.push(val);
                }
            }
            let count = taken_b.answers.len() - before;
            if count > 0 {
                taken_b.takes.push((start, count));
            }
        },
    );
    let mut all_b = Vec::with_capacity(taken.len());
    for b in taken {
        if !b.answers.is_empty() {
            all_b.push(b);
        }
    }
    (out_a, in_index_order(all_b))
}

/// [`map`] that starts `items` in slice order, each on the next free thread,
/// and then runs [`for_each_mut`] over `outputs` in place as one shared body
/// of work without allocating per-worker collection buffers.
pub fn map_in_order_then_for_each_mut<T: Sync, A: Send, B: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    outputs: &mut [B],
    fill: impl Fn(&mut B) + Sync,
) -> Vec<A> {
    let out_len = outputs.len();
    let out_ptr = MutSlicePtr(outputs.as_mut_ptr());
    let (out_a, _) = run_in_order_then(
        items,
        work,
        out_len,
        || (),
        |(), range| {
            // SAFETY: Each `Takes` chunk is handed out at most once, so
            // `range` lies within `0..out_len` and is strictly disjoint from
            // every other worker's range. All workers join before `outputs`
            // is accessed again.
            let chunk = unsafe { out_ptr.slice_mut(range) };
            chunk.iter_mut().for_each(&fill);
        },
    );
    out_a
}

/// [`map`] with scratch: each thread takes its own clone of `init` and keeps
/// it across the items it takes, so `work` may cache in it answers that do
/// not depend on the item.
pub fn map_with<T: Sync, S: Clone + Send, R: Send>(
    items: &[T],
    init: S,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    if caller_takes() {
        return pulled_dense(Takes::chunked(items.len()), init, |scratch, index| {
            work(scratch, &items[index])
        });
    }
    items
        .par_iter()
        .map_with(init, |scratch, item| work(scratch, item))
        .collect()
}

/// The indices below `len` that `keep` selects, in ascending order.
pub fn select_indices(len: usize, keep: impl Fn(usize) -> bool + Sync) -> Vec<usize> {
    filter_map_indices(len, |index| keep(index).then_some(index))
}

/// `work`'s answers for every index `0..len`, in ascending index order,
/// writing directly into one pre-allocated output vector.
#[cfg(test)]
pub fn map_indices<R: Send>(len: usize, work: impl Fn(usize) -> R + Sync) -> Vec<R> {
    if caller_takes() {
        return pulled_dense(Takes::chunked(len), (), |(), index| work(index));
    }
    (0..len).into_par_iter().map(&work).collect()
}

/// `work`'s answers for every index `0..len` in ascending order, with
/// per-worker local initialization `init` invoked once on each participating
/// thread (supporting `!Send` guards such as `SharedCellDummy::detach` held
/// across a worker's items).
pub fn map_indices_with_worker_init<S, R: Send>(
    len: usize,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> Vec<R> {
    if caller_takes() {
        return pulled_dense_with_init(Takes::chunked(len), &init, &work);
    }
    (0..len)
        .into_par_iter()
        .map_init(&init, |state, index| work(state, index))
        .collect()
}

/// `pick`'s answers for the indices below `len` it answers, in ascending
/// index order.
pub fn filter_map_indices<R: Send>(
    len: usize,
    pick: impl Fn(usize) -> Option<R> + Sync,
) -> Vec<R> {
    if caller_takes() {
        return pulled(Takes::chunked(len), (), |(), index| pick(index));
    }
    // A shared reference to a `Sync` closure is `Send`.
    (0..len).into_par_iter().filter_map(&pick).collect()
}

/// Raw pointer to a `&mut [T]` shared across workers that each claim strictly
/// disjoint index ranges from an atomic counter.
struct MutSlicePtr<T>(*mut T);

// SAFETY: Workers claim strictly disjoint index ranges from an atomic counter;
// no two threads alias the same element and all workers join before returning.
unsafe impl<T: Send> Sync for MutSlicePtr<T> {}
// SAFETY: Same disjoint-range access invariant as `Sync`.
unsafe impl<T: Send> Send for MutSlicePtr<T> {}

impl<T> Clone for MutSlicePtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for MutSlicePtr<T> {}

impl<T> MutSlicePtr<T> {
    #[inline]
    unsafe fn slice_mut<'a>(self, range: Range<usize>) -> &'a mut [T] {
        // SAFETY: Caller guarantees `range` lies within the original slice and
        // is disjoint from all concurrent borrows for lifetime `'a`.
        unsafe { std::slice::from_raw_parts_mut(self.0.add(range.start), range.len()) }
    }
}

/// `work` on every item in place.
pub fn for_each_mut<T: Send>(items: &mut [T], work: impl Fn(&mut T) + Sync) {
    if items.is_empty() {
        return;
    }
    if !caller_takes() {
        return items.par_iter_mut().for_each(&work);
    }
    let takes = Takes::chunked(items.len());
    let next = AtomicUsize::new(0);
    let ptr = MutSlicePtr(items.as_mut_ptr());
    side_by_side(
        takes.count(),
        (),
        || takes.left_from(next.load(Ordering::Relaxed)),
        |()| {
            while let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) {
                // SAFETY: Each `take` index is handed out once, so `range` is
                // strictly disjoint from every other worker's range and within
                // `0..items.len()`. All workers join inside `side_by_side`
                // before `items` is accessed again.
                let chunk = unsafe { ptr.slice_mut(range) };
                chunk.iter_mut().for_each(&work);
            }
        },
    );
}

/// Whether `test` holds for any index below `len`.
pub fn any_index(len: usize, test: impl Fn(usize) -> bool + Sync) -> bool {
    if !caller_takes() {
        return (0..len).into_par_iter().any(&test);
    }
    let takes = Takes::chunked(len);
    let next = AtomicUsize::new(0);
    let found = AtomicBool::new(false);
    side_by_side(
        takes.count(),
        (),
        || !found.load(Ordering::Relaxed) && takes.left_from(next.load(Ordering::Relaxed)),
        |()| {
            while !found.load(Ordering::Relaxed) {
                let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) else {
                    break;
                };
                if range.into_iter().any(&test) {
                    found.store(true, Ordering::Relaxed);
                }
            }
        },
    );
    found.into_inner()
}

/// Run `pooled` on the worker pool while `here` runs on this thread, and
/// return once both are done. Only `pooled` crosses threads, so `here` may
/// hold this thread's `&mut` borrows and read its thread-locals. A panic in
/// either resumes on the caller. Beside a one-worker pool ([`runs_alone`])
/// this thread runs `pooled` and then `here`, as the browser does.
#[cfg(not(target_arch = "wasm32"))]
pub fn alongside(pooled: impl FnOnce() + Send, here: impl FnOnce()) {
    if runs_alone() {
        pooled();
        return here();
    }
    rayon::in_place_scope(|scope| {
        scope.spawn(move |_| pooled());
        here();
    });
}

/// The browser's main thread traps if it waits on a contended lock, so it runs
/// no engine work while the pool does: `pooled` (whose own parallel work runs
/// on the pool) finishes before `here` starts. The two share only reads, so
/// their order changes no result.
#[cfg(target_arch = "wasm32")]
pub fn alongside(pooled: impl FnOnce() + Send, here: impl FnOnce()) {
    pooled();
    here();
}

/// Drop `value` on the worker pool, so the caller does not wait for it to be
/// freed. The browser drops it here: its pool may not run. So does a thread
/// beside a one-worker pool ([`runs_alone`]).
pub fn drop_on_pool<T: Send + 'static>(value: T) {
    #[cfg(not(target_arch = "wasm32"))]
    if !runs_alone() {
        return rayon::spawn(move || drop(value));
    }
    drop(value);
}

/// rayon's global pool as the game starts it: each worker has the game's
/// stack and a name. A helper's item runs on the calling thread or on a
/// worker ([`side_by_side`]), so with rayon's default 2 MiB a deep item that
/// fits the simulation thread could overflow a worker. A crash report then
/// names the worker.
#[cfg(not(target_arch = "wasm32"))]
pub fn worker_pool() -> rayon::ThreadPoolBuilder {
    rayon::ThreadPoolBuilder::new()
        .stack_size(crate::util::GAME_STACK_BYTES)
        .thread_name(|index| format!("worker {index}"))
}

/// Start the global pool from [`worker_pool`], before anything uses it. A
/// second call does nothing; a pool something else already started stays,
/// with a warning.
#[cfg(not(target_arch = "wasm32"))]
pub fn start_worker_pool() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if let Err(error) = worker_pool().build_global() {
            log::warn!("The worker pool keeps rayon's default stack: {error}");
        }
    });
}

/// Run a fixture on the pool's only worker so deferred drops stay queued until it yields.
#[cfg(all(not(target_arch = "wasm32"), any(test, feature = "test-support")))]
pub fn on_single_worker_for_test(work: impl FnOnce() + Send) {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("a worker pool")
        .install(work);
}

/// Whether the calling thread takes items itself ([`side_by_side`]): it is
/// outside the pool, where waiting for the workers is sleeping. The
/// browser's threaded build always leaves the items to the pool, as its main
/// thread runs no engine work while the pool does (see [`alongside`]).
fn caller_takes() -> bool {
    cfg!(not(target_arch = "wasm32")) && rayon::current_thread_index().is_none()
}

/// Whether this thread, outside the pool, does the helpers' work alone: the
/// pool has one worker (`--threads 1`, as each of many games sharing a
/// machine runs). Enlisting that worker would wake it for every call, and the
/// caller would sleep until it answered, while the worker, once idle, spins
/// in `sched_yield` before it sleeps: kernel time that a one-thread game
/// spends instead of simulating. No result depends on which thread takes an
/// item.
fn runs_alone() -> bool {
    caller_takes() && rayon::current_num_threads() == 1
}

/// How a call's indices are handed out: the first `singles` one at a time,
/// in order, and the rest `step` at a time.
#[derive(Clone, Copy)]
struct Takes {
    len: usize,
    singles: usize,
    step: usize,
}

impl Takes {
    /// `len` indices one at a time, for items that are costly or must start
    /// in order.
    fn one_by_one(len: usize) -> Self {
        Self {
            len,
            singles: len,
            step: 1,
        }
    }

    /// `len` indices a few at a time: enough that taking them costs little
    /// beside the work, few enough that a faster thread takes what a slower
    /// one leaves. A short list goes one at a time, since its items may be
    /// costly.
    fn chunked(len: usize) -> Self {
        Self::one_by_one(0).then_chunked(len)
    }

    /// These takes, then `len` more indices a few at a time.
    fn then_chunked(self, len: usize) -> Self {
        Self {
            len: self.len + len,
            singles: self.len,
            step: (len / ((rayon::current_num_threads() + 1) * 16)).max(1),
        }
    }

    /// How many takes hand out every index.
    fn count(self) -> usize {
        self.singles + (self.len - self.singles).div_ceil(self.step)
    }

    /// Whether take `take` still hands out indices.
    fn left_from(self, take: usize) -> bool {
        take < self.count()
    }

    /// The indices of take `take`; `None` once all are handed out.
    fn range(self, take: usize) -> Option<Range<usize>> {
        if take < self.singles {
            return Some(take..take + 1);
        }
        let start = (take - self.singles)
            .checked_mul(self.step)?
            .checked_add(self.singles)?;
        (start < self.len).then(|| start..self.len.min(start + self.step))
    }
}

/// What one thread took of a call: its answers in the order it made them,
/// and for each take that answered, its first index and how many answers.
struct Taken<R> {
    answers: Vec<R>,
    takes: Vec<(usize, usize)>,
}

/// Dense version of [`pulled`] for 1:1 index-to-answer maps: allocates a
/// single output vector of length `takes.len` and writes each worker's
/// disjoint ranges straight into place, avoiding per-worker reallocs and
/// `in_index_order` copies/merges.
fn pulled_dense<S: Clone + Send, R: Send>(
    takes: Takes,
    init: S,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> Vec<R> {
    if takes.len == 0 {
        return Vec::new();
    }
    let next = AtomicUsize::new(0);
    let mut out: Vec<MaybeUninit<R>> = Vec::with_capacity(takes.len);
    // SAFETY: `MaybeUninit<R>` requires no initialization.
    unsafe {
        out.set_len(takes.len);
    }
    let out_ptr = DenseOutPtr(out.as_mut_ptr());
    let pull = |scratch: &mut S| {
        let mut written = WorkerWritten::new(out_ptr);
        while let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) {
            written.begin_range(range.start);
            for index in range {
                written.write(index, work(scratch, index));
            }
            written.finish_range();
        }
        written
    };
    debug_assert!(caller_takes(), "pulled_dense is called only off-pool");
    let written: Vec<WorkerWritten<R>> = side_by_side(
        takes.count(),
        init,
        || takes.left_from(next.load(Ordering::Relaxed)),
        pull,
    );
    finalize_dense_out(out, written)
}

/// Variant of [`pulled_dense`] that constructs per-worker state on the worker
/// thread itself, allowing `!Send` thread-local guards.
fn pulled_dense_with_init<S, R: Send>(
    takes: Takes,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> Vec<R> {
    if takes.len == 0 {
        return Vec::new();
    }
    let next = AtomicUsize::new(0);
    let mut out: Vec<MaybeUninit<R>> = Vec::with_capacity(takes.len);
    // SAFETY: `MaybeUninit<R>` requires no initialization.
    unsafe {
        out.set_len(takes.len);
    }
    let out_ptr = DenseOutPtr(out.as_mut_ptr());
    let pull = |(): &mut ()| {
        let mut scratch = init();
        let mut written = WorkerWritten::new(out_ptr);
        while let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) {
            written.begin_range(range.start);
            for index in range {
                written.write(index, work(&mut scratch, index));
            }
            written.finish_range();
        }
        written
    };
    debug_assert!(caller_takes(), "pulled_dense is called only off-pool");
    let written: Vec<WorkerWritten<R>> = side_by_side(
        takes.count(),
        (),
        || takes.left_from(next.load(Ordering::Relaxed)),
        pull,
    );
    finalize_dense_out(out, written)
}

/// `work`'s answers for the indices of `takes` it answers, in index order,
/// each thread with its own clone of `init`. Off the pool the caller takes
/// indices beside the workers it enlists ([`side_by_side`]); on it, a puller
/// per worker does, where a busy worker's puller starts late and finds none
/// left.
fn pulled<S: Clone + Send, R: Send>(
    takes: Takes,
    init: S,
    work: impl Fn(&mut S, usize) -> Option<R> + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let worker_est = (rayon::current_num_threads() + 1).max(1);
    let init_cap = (takes.len / (worker_est * 4)).min(512);
    let pull = |scratch: &mut S| {
        let mut taken = Taken {
            answers: Vec::with_capacity(init_cap),
            takes: Vec::new(),
        };
        while let Some(range) = takes.range(next.fetch_add(1, Ordering::Relaxed)) {
            let (start, before) = (range.start, taken.answers.len());
            taken
                .answers
                .extend(range.filter_map(|index| work(scratch, index)));
            if taken.answers.len() > before {
                taken.takes.push((start, taken.answers.len() - before));
            }
        }
        taken
    };
    let taken: Vec<Taken<R>> = if caller_takes() {
        side_by_side(
            takes.count(),
            init,
            || takes.left_from(next.load(Ordering::Relaxed)),
            pull,
        )
    } else {
        (0..rayon::current_num_threads().min(takes.count()))
            .into_par_iter()
            .with_max_len(1)
            .map_with(init, |scratch, _| pull(scratch))
            .collect()
    };
    in_index_order(taken)
}

/// Every thread's answers as one list in index order. A thread takes
/// ascending indices, so each one's answers are in order already.
fn in_index_order<R>(mut taken: Vec<Taken<R>>) -> Vec<R> {
    taken.retain(|taken| !taken.answers.is_empty());
    if taken.len() <= 1 {
        return taken.pop().map_or_else(Vec::new, |taken| taken.answers);
    }
    let mut order: Vec<(usize, usize, usize)> = taken
        .iter()
        .enumerate()
        .flat_map(|(taker, taken)| {
            let takes = taken.takes.iter();
            takes.map(move |&(start, count)| (start, taker, count))
        })
        .collect();
    order.sort_unstable_by_key(|&(start, ..)| start);
    let mut answers: Vec<_> = taken
        .into_iter()
        .map(|taken| taken.answers.into_iter())
        .collect();
    let mut ordered = Vec::with_capacity(answers.iter().map(ExactSizeIterator::len).sum());
    for (_, taker, count) in order {
        ordered.extend(answers[taker].by_ref().take(count));
    }
    ordered
}

thread_local! {
    /// Whether this thread, outside the pool, is pulling its own share of a
    /// call ([`side_by_side`]).
    static PULLING: Cell<bool> = const { Cell::new(false) };
}

/// `pull` on this thread and on the workers it enlists, each with its own
/// clone of `scratch`, until every one has returned: their answers, this
/// thread's first. `takes` is how many takes the call has; no more threads
/// pull than that, nor than [`most_helpers`] and this one.
///
/// This thread sends for one worker and pulls at once. Each worker that
/// arrives sends for two more while `work_left`, and pulls too, so the pool
/// wakes as fast as rayon's own splitting wakes it, and no faster than the
/// work lasts: a list this thread finishes before help arrives wakes one
/// worker. A job no late worker claims is run by the worker that sent for
/// it, and finds nothing left. So this thread waits at the end for the items
/// under way, or for its first helper to arrive.
///
/// A call from inside this thread's own share pulls alone: the workers are
/// busy with the outer call's items, and rayon's scope would have this
/// thread sleep until one came free to find nothing left.
fn side_by_side<S: Clone + Send, T: Send>(
    takes: usize,
    mut scratch: S,
    work_left: impl Fn() -> bool + Sync,
    pull: impl Fn(&mut S) -> T + Sync,
) -> Vec<T> {
    // A worker's share of pooled work never reaches a test's RNG trace, so
    // this thread's share stays out of it too.
    #[cfg(any(test, feature = "test-support"))]
    let _untraced = crate::sim::rng::untraced_draws();
    let helpers = if PULLING.get() || runs_alone() {
        0
    } else {
        most_helpers().min(takes.saturating_sub(1))
    };
    if helpers == 0 {
        return vec![pull(&mut scratch)];
    }
    struct Pulling;
    impl Drop for Pulling {
        fn drop(&mut self) {
            PULLING.set(false);
        }
    }
    let mut theirs: Vec<Option<T>> = std::iter::repeat_with(|| None).take(helpers).collect();
    let mut mine = None;
    rayon::in_place_scope(|scope| {
        enlist(scope, &mut theirs, &scratch, &work_left, &pull);
        PULLING.set(true);
        let _pulling = Pulling;
        mine = Some(pull(&mut scratch));
    });
    mine.into_iter()
        .chain(theirs.into_iter().flatten())
        .collect()
}

/// The most workers a call off the pool enlists: all of them, but with the
/// caller no more threads than the machine has cores, so that a pool as
/// large as the machine and the caller do not take turns on a core. At
/// least one, so the pool is always asked.
fn most_helpers() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    let cores =
        *CORES.get_or_init(|| std::thread::available_parallelism().map_or(usize::MAX, usize::from));
    rayon::current_num_threads().min(cores.saturating_sub(1).max(1))
}

/// Send for a worker to `pull` into the first of `slots` with a clone of
/// `scratch`. When it arrives it first sends for two more, each with half of
/// the other slots, if `work_left`.
fn enlist<'scope, S, T, L, P>(
    scope: &rayon::Scope<'scope>,
    slots: &'scope mut [Option<T>],
    scratch: &S,
    work_left: &'scope L,
    pull: &'scope P,
) where
    S: Clone + Send + 'scope,
    T: Send,
    L: Fn() -> bool + Sync,
    P: Fn(&mut S) -> T + Sync,
{
    let Some((slot, rest)) = slots.split_first_mut() else {
        return;
    };
    let mut scratch = scratch.clone();
    scope.spawn(move |scope| {
        if work_left() {
            let (left, right) = rest.split_at_mut(rest.len().div_ceil(2));
            enlist(scope, left, &scratch, work_left, pull);
            enlist(scope, right, &scratch, work_left, pull);
        }
        *slot = Some(pull(&mut scratch));
    });
}

#[cfg(all(test, tests_sim_base))]
mod tests {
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
                while !answered.load(Ordering::Relaxed)
                    && waiting.elapsed() < Duration::from_secs(5)
                {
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
        let mut pooled_sum = 0;
        let mut here_thread = None;
        super::alongside(
            || pooled_sum = super::map(&items, |item| item * 3).iter().sum(),
            || here_thread = Some(std::thread::current().id()),
        );
        assert_eq!(
            (here_thread, pooled_sum),
            (Some(std::thread::current().id()), 3 * 499_500)
        );
        // On a one-thread pool's own worker, the caller runs the pooled work.
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("a worker pool");
        let mut ran = false;
        pool.install(|| super::alongside(|| ran = true, || ()));
        assert!(ran);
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
    fn dense_map_drops_initialized_items_cleanly_on_panic() {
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
    fn dense_joined_map_and_zst_drop_cleanly_across_modes() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        struct ZstDrop(Arc<AtomicUsize>);
        impl Drop for ZstDrop {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        // 1. Asymmetric empties and map_indices ordering.
        let (a_empty, b_full) =
            super::map_in_order_then_filter_map_indices::<u8, u8, usize>(&[], |_, &x| x, 32, |i| {
                (i % 3 == 0).then_some(i)
            });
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

        // 3. Panic in `pick` after `work` populated `out_a`, both off-pool and on-pool.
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
                "on_pool={on_pool}: all out_a items must drop on pick panic"
            );
        }

        // 4. `map_indices_with_worker_init` supports `!Send` per-worker state,
        // empty inputs, exact index order, and panic drop safety.
        assert!(super::map_indices_with_worker_init(0, || std::rc::Rc::new(0usize), |_, i| i).is_empty());
        let ordered = super::map_indices_with_worker_init(
            128,
            || std::rc::Rc::new(7usize),
            |rc, i| i * 3 + **rc,
        );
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
        assert!(super::map_in_order_then_for_each_mut::<u8, u8, usize>(
            &[],
            |_, &x| x,
            &mut empty_out,
            |_| panic!("empty outputs must not execute"),
        )
        .is_empty());
        let mut out_only: Vec<usize> = (0..32).collect();
        assert!(super::map_in_order_then_for_each_mut::<u8, u8, usize>(
            &[],
            |_, &x| x,
            &mut out_only,
            |slot| *slot = *slot * 4 + 3,
        )
        .is_empty());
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
}
