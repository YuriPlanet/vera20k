//! Single-threaded wasm execution of the existing independent work items.
pub fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    items.iter().map(work).collect()
}
pub fn map_in_order_then_filter_map_indices<T: Sync, A: Send, B: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    len: usize,
    pick: impl Fn(usize) -> Option<B> + Sync,
) -> (Vec<A>, Vec<B>) {
    let of_items = items
        .iter()
        .enumerate()
        .map(|(index, item)| work(index, item))
        .collect();
    (of_items, filter_map_indices(len, pick))
}
pub fn map_in_order_then_for_each_mut<T: Sync, A: Send, B: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> A + Sync,
    outputs: &mut [B],
    fill: impl Fn(&mut B) + Sync,
) -> Vec<A> {
    let of_items = items
        .iter()
        .enumerate()
        .map(|(index, item)| work(index, item))
        .collect();
    for_each_mut(outputs, fill);
    of_items
}
pub fn map_with<T: Sync, S: Clone + Send, R: Send>(
    items: &[T],
    mut init: S,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    items.iter().map(|item| work(&mut init, item)).collect()
}
pub fn map_indices_with_worker_init<S, R: Send>(
    len: usize,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> Vec<R> {
    if len == 0 {
        return Vec::new();
    }
    let mut state = init();
    (0..len).map(|index| work(&mut state, index)).collect()
}
pub fn select_indices(len: usize, keep: impl Fn(usize) -> bool + Sync) -> Vec<usize> {
    (0..len).filter(|&i| keep(i)).collect()
}
pub fn filter_map_indices<R: Send>(
    len: usize,
    pick: impl Fn(usize) -> Option<R> + Sync,
) -> Vec<R> {
    (0..len).filter_map(pick).collect()
}
pub fn for_each_mut<T: Send>(items: &mut [T], work: impl Fn(&mut T) + Sync) {
    items.iter_mut().for_each(work);
}
pub fn any_index(len: usize, test: impl Fn(usize) -> bool + Sync) -> bool {
    (0..len).any(test)
}
pub fn alongside(pooled: impl FnOnce() + Send, here: impl FnOnce()) {
    pooled();
    here();
}
pub fn drop_on_pool<T: Send + 'static>(value: T) {
    drop(value);
}

#[cfg(all(test, tests_sim_base, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::sim::parallel as native;

    #[test]
    fn serial_work_preserves_native_order_and_completion() {
        // Independent work must agree regardless of scheduling or worker count.
        let input = [7, 1, 9, 0, 4];
        assert_eq!(map(&input, |x| x * x), native::map(&input, |x| x * x));
        let joined = |index: usize, x: &i32| x * 10 + index as i32;
        assert_eq!(
            map_in_order_then_filter_map_indices(&input, joined, 17, |x| (x % 3 == 0)
                .then_some(x * 2)),
            native::map_in_order_then_filter_map_indices(&input, joined, 17, |x| (x % 3 == 0)
                .then_some(x * 2))
        );
        let mut serial_out: Vec<usize> = (0..17).collect();
        let mut native_out: Vec<usize> = (0..17).collect();
        assert_eq!(
            map_in_order_then_for_each_mut(&input, joined, &mut serial_out, |x| *x = *x * 3 + 1),
            native::map_in_order_then_for_each_mut(&input, joined, &mut native_out, |x| {
                *x = *x * 3 + 1
            }),
        );
        assert_eq!(serial_out, native_out);
        let work = |scratch: &mut Vec<i32>, x: &i32| {
            scratch.clear();
            scratch.push(x * x);
            scratch[0]
        };
        assert_eq!(
            map_with(&input, Vec::new(), work),
            native::map_with(&input, Vec::new(), work)
        );
        let init_work = |scratch: &mut Vec<usize>, index: usize| {
            scratch.clear();
            scratch.push(index * 3 + 1);
            scratch[0]
        };
        assert_eq!(
            map_indices_with_worker_init(17, Vec::new, init_work),
            native::map_indices_with_worker_init(17, Vec::new, init_work)
        );
        assert_eq!(
            select_indices(17, |x| x % 3 == 0),
            native::select_indices(17, |x| x % 3 == 0)
        );
        assert_eq!(
            filter_map_indices(17, |x| (x % 3 == 0).then_some(x * 2)),
            native::filter_map_indices(17, |x| (x % 3 == 0).then_some(x * 2))
        );
        let (mut serial, mut pooled) = (input, input);
        for_each_mut(&mut serial, |x| *x += 1);
        native::for_each_mut(&mut pooled, |x| *x += 1);
        assert_eq!(serial, pooled);
        assert_eq!(
            any_index(17, |x| x == 16),
            native::any_index(17, |x| x == 16)
        );
        assert!(!any_index(0, |_| panic!("empty work must not execute")));
        let (mut first, mut second) = (false, false);
        alongside(|| first = true, || second = true);
        assert!(first && second);
    }
}
