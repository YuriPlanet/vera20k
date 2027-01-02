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
use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use rayon::prelude::*;

/// `work` over every item, results in item order. Threads take the items a
/// few at a time, so slower cores (efficiency cores, a busy host) take fewer.
/// A worker's panic resumes on the caller.
pub fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    map_with(items, (), |(), item| work(item))
}

/// Give each worker exclusive access to an item. Collect in input order.
pub fn map_mut<T: Send, R: Send>(items: &mut [T], work: impl Fn(&mut T) -> R + Sync) -> Vec<R> {
    items.par_iter_mut().map(&work).collect()
}

/// Reuse both columns and fill them in the same order.
pub fn map_pairs<T: Sync, A: Send, B: Send>(
    items: &[T],
    mut columns: (Vec<A>, Vec<B>),
    work: impl Fn(&T) -> (A, B) + Sync,
) -> (Vec<A>, Vec<B>) {
    items
        .par_iter()
        .map(&work)
        .unzip_into_vecs(&mut columns.0, &mut columns.1);
    columns
}

/// Each key includes the final tie breaker, so the order is total.
pub fn extend_sorted<K: Ord + Send>(out: &mut Vec<K>, len: usize, key: impl Fn(usize) -> K + Sync) {
    let first = out.len();
    if len >= 4096 {
        out.par_extend((0..len).into_par_iter().map(&key));
        out[first..].par_sort_unstable();
    } else {
        out.extend((0..len).map(key));
        out[first..].sort_unstable();
    }
}

/// Shared implementation for running `items` one-by-one in order followed by
/// chunked tail ranges `0..tail_len` across the same worker pool.
fn run_in_order_then<T: Sync, A: Send, W: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    tail_len: usize,
    init_tail: impl Fn() -> W + Sync,
    on_tail: impl Fn(&mut W, usize, Range<usize>) + Sync,
) -> (Vec<A>, Vec<W>) {
    let item_count = items.len();
    let takes = Takes::one_by_one(item_count).then_chunked(tail_len);
    let next = AtomicUsize::new(0);
    let pull = |(): &mut ()| {
        let mut first = Taken::new(item_count);
        let mut tail = init_tail();
        while let Some((ticket, range)) = takes.next(&next) {
            if range.start < item_count {
                let index = range.start;
                first.record(index, std::iter::once(work(index, &items[index])));
            } else {
                on_tail(
                    &mut tail,
                    ticket - item_count,
                    range.start - item_count..range.end - item_count,
                );
            }
        }
        (first, tail)
    };
    let pairs: Vec<(Taken<A>, W)> = if caller_takes() {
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
    let (first, tail) = pairs.into_iter().unzip();
    (in_index_order(first, item_count), tail)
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
    let (first, tail) = run_in_order_then(
        items,
        work,
        len,
        || Taken::new(len),
        |taken, ticket, range| taken.record(ticket, range.filter_map(&pick)),
    );
    (first, in_index_order(tail, Takes::chunked(len).count()))
}

/// [`map`] that starts `items` in slice order, each on the next free thread,
/// then gives each worker disjoint chunks of `outputs` to fill in place.
pub fn map_in_order_then_for_each_mut<T: Sync, A: Send, B: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    outputs: &mut [B],
    fill: impl Fn(&mut B) + Sync,
) -> Vec<A> {
    let len = outputs.len();
    let chunks = chunks(outputs);
    run_in_order_then(
        items,
        work,
        len,
        || (),
        |(), ticket, _| {
            chunks(ticket).iter_mut().for_each(&fill);
        },
    )
    .0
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
        return collect(
            items.len(),
            init,
            || (),
            |scratch, (), index| Some(work(scratch, &items[index])),
        );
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

#[cfg(test)]
fn map_indices<R: Send>(len: usize, work: impl Fn(usize) -> R + Sync) -> Vec<R> {
    map_indices_with_worker_init(len, || (), |(), index| work(index))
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
        return collect(len, (), init, |(), scratch, index| {
            Some(work(scratch, index))
        });
    }
    (0..len)
        .into_par_iter()
        .map_init(&init, |state, index| work(state, index))
        .collect()
}

/// `pick`'s answers for the indices below `len` it answers, in ascending
/// index order.
pub fn filter_map_indices<R: Send>(len: usize, pick: impl Fn(usize) -> Option<R> + Sync) -> Vec<R> {
    if caller_takes() {
        return collect(len, (), || (), |(), (), index| pick(index));
    }
    // A shared reference to a `Sync` closure is `Send`.
    (0..len).into_par_iter().filter_map(&pick).collect()
}

/// Split the slice once. Each ticket takes a different chunk and releases
/// its guard before calling any simulation code. The slice references stay
/// borrowed for the entire call, including panic unwinding.
fn chunks<'a, T: Send>(items: &'a mut [T]) -> impl Fn(usize) -> &'a mut [T] + Sync {
    let step = Takes::chunked(items.len()).step;
    let slices: Vec<_> = items
        .chunks_mut(step)
        .map(crate::util::sync::Mutex::new)
        .collect();
    move |ticket: usize| std::mem::take(&mut *slices[ticket].lock().expect("single chunk owner"))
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
    let chunks = chunks(items);
    side_by_side(
        takes.count(),
        (),
        || takes.left_from(next.load(Ordering::Relaxed)),
        |()| {
            while let Some((ticket, _)) = takes.next(&next) {
                chunks(ticket).iter_mut().for_each(&work);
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
                let Some((_, range)) = takes.next(&next) else {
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
/// return both results in that order. Only `pooled` crosses threads, so `here` may
/// hold this thread's `&mut` borrows and read its thread-locals. A panic in
/// either resumes on the caller. Beside a one-worker pool ([`runs_alone`])
/// this thread runs `pooled` and then `here`, as the browser does.
#[cfg(not(target_arch = "wasm32"))]
pub fn alongside<A: Send, B>(
    pooled: impl FnOnce() -> A + Send,
    here: impl FnOnce() -> B,
) -> (A, B) {
    if runs_alone() {
        return (pooled(), here());
    }
    let mut result = None;
    let local = rayon::in_place_scope(|scope| {
        let out = &mut result;
        scope.spawn(move |_| *out = Some(pooled()));
        here()
    });
    (
        result.expect("the pool returned before the scope closed"),
        local,
    )
}

/// The browser's main thread traps if it waits on a contended lock, so it runs
/// no engine work while the pool does: `pooled` (whose own parallel work runs
/// on the pool) finishes before `here` starts. The two share only reads, so
/// their order changes no result.
#[cfg(target_arch = "wasm32")]
pub fn alongside<A: Send, B>(
    pooled: impl FnOnce() -> A + Send,
    here: impl FnOnce() -> B,
) -> (A, B) {
    (pooled(), here())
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

/// The worker pool's thread count. Callers use it only to decide whether to
/// split independent work across the pool; results keep item order.
pub fn pool_threads() -> usize {
    rayon::current_num_threads()
}

/// rayon's global pool as the game starts it: each worker has the game's
/// stack and a name. A helper's item runs on the calling thread or on a
/// worker ([`side_by_side`]), so with rayon's default 2 MiB a deep item that
/// fits the simulation thread could overflow a worker. A crash report then
/// names the worker.
#[cfg(not(target_arch = "wasm32"))]
pub fn worker_pool() -> rayon::ThreadPoolBuilder {
    let builder = rayon::ThreadPoolBuilder::new()
        .stack_size(crate::util::GAME_STACK_BYTES)
        .thread_name(|index| format!("worker {index}"));
    // Horizon (Switch) exposes 3 application cores; cap Rayon workers at 2 so
    // the render, audio, and GPU handoff threads keep scheduling headroom.
    #[cfg(target_os = "horizon")]
    let builder = builder.num_threads(2);
    builder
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

    /// The unique ticket determines both the work and where its answers go.
    fn next(self, next: &AtomicUsize) -> Option<(usize, Range<usize>)> {
        let take = next.fetch_add(1, Ordering::Relaxed);
        if take < self.singles {
            return Some((take, take..take + 1));
        }
        let start = (take - self.singles)
            .checked_mul(self.step)?
            .checked_add(self.singles)?;
        (start < self.len).then(|| (take, start..self.len.min(start.saturating_add(self.step))))
    }
}

/// What one thread took of a call: its answers in the order it made them,
/// and for each ticket that answered, its number and how many answers.
struct Taken<R> {
    answers: Vec<R>,
    takes: Vec<(usize, usize)>,
}

impl<R> Taken<R> {
    fn new(len: usize) -> Self {
        let share = len / ((rayon::current_num_threads() + 1) * 4);
        Self {
            answers: Vec::with_capacity(share.min(512)),
            takes: Vec::new(),
        }
    }

    fn record(&mut self, ticket: usize, values: impl Iterator<Item = R>) {
        let before = self.answers.len();
        self.answers.extend(values);
        if self.answers.len() > before {
            self.takes.push((ticket, self.answers.len() - before));
        }
    }
}

/// Each thread owns and drops its answers. A short or empty selection
/// and a full row use the same ordered merge. Thread-local scratch may
/// borrow a cell reader that cannot cross a thread boundary.
fn collect<S: Clone + Send, L, R: Send>(
    len: usize,
    init: S,
    local: impl Fn() -> L + Sync,
    work: impl Fn(&mut S, &mut L, usize) -> Option<R> + Sync,
) -> Vec<R> {
    if len == 0 {
        return Vec::new();
    }
    let takes = Takes::chunked(len);
    let next = AtomicUsize::new(0);
    let taken = side_by_side(
        takes.count(),
        init,
        || takes.left_from(next.load(Ordering::Relaxed)),
        |scratch| {
            let mut here = local();
            let mut taken = Taken::new(len);
            while let Some((ticket, range)) = takes.next(&next) {
                taken.record(
                    ticket,
                    range.filter_map(|index| work(scratch, &mut here, index)),
                );
            }
            taken
        },
    );
    in_index_order(taken, takes.count())
}

/// Every thread's answers as one list in index order. A thread takes
/// ascending indices, so each one's answers are in order already.
fn in_index_order<R>(mut taken: Vec<Taken<R>>, tickets: usize) -> Vec<R> {
    taken.retain(|taken| !taken.answers.is_empty());
    if taken.len() <= 1 {
        return taken.pop().map_or_else(Vec::new, |taken| taken.answers);
    }
    let mut order = vec![(0, 0); tickets];
    for (worker, batch) in taken.iter().enumerate() {
        for &(ticket, count) in &batch.takes {
            order[ticket] = (worker, count);
        }
    }
    let mut answers: Vec<_> = taken
        .into_iter()
        .map(|taken| taken.answers.into_iter())
        .collect();
    let mut ordered = Vec::with_capacity(answers.iter().map(ExactSizeIterator::len).sum());
    for (worker, count) in order {
        if count != 0 {
            ordered.extend(answers[worker].by_ref().take(count));
        }
    }
    ordered
}

thread_local! {
    /// Whether this thread, outside the pool, is pulling its own share of a
    /// call ([`side_by_side`]).
    static PULLING: Cell<bool> = const { Cell::new(false) };
}

/// The caller starts immediately and lends the pool one job. Its first
/// worker invites the others while there is still work to claim. Each
/// participant owns its scratch and a single result slot.
///
/// A nested call on the caller stays there. Waiting for the occupied
/// pool would delay the outer call.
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
        let (lead, rest) = theirs.split_first_mut().expect("at least one helper");
        let (pull, waiting) = (&pull, &work_left);
        let mut state = scratch.clone();
        scope.spawn(move |scope| {
            for slot in rest {
                if !waiting() {
                    break;
                }
                let mut local = state.clone();
                scope.spawn(move |_| *slot = Some(pull(&mut local)));
            }
            *lead = Some(pull(&mut state));
        });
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

#[cfg(all(test, tests_sim_execution))]
mod tests;
