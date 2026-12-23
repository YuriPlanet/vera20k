//! The corridor search's open list: a four-ary min-heap ordered by one
//! integer key per entry, the entry's total above its push number.
//!
//! A binary32 total that is finite and not negative orders as its bits do,
//! so comparing two keys compares the totals and, between equal totals, the
//! order the entries came in. No two keys are equal, so which entry leaves
//! next never depends on the heap's shape: any correct heap given the same
//! pushes gives the same pops, on every platform and thread count. The
//! stock search keeps gamemd's binary heap, where equal totals leave in the
//! order its array happens to hold them.
//!
//! Four children per parent halve the levels a sift walks, and the keys sit
//! in their own array, so choosing among four children reads one run of
//! four keys. Pure scratch reused by one thread's searches: cleared before
//! each search, never saved or hashed.

use super::AStarNode;

#[derive(Debug, Default)]
pub(super) struct QuadHeap {
    /// Each entry's key: the total's bits above the push number.
    keys: Vec<u64>,
    /// Each entry's node, at its key's index.
    nodes: Vec<AStarNode>,
    /// The next push's number. Numbers restart with every search; a search
    /// pushes at most about ten entries per expansion, far below `u32::MAX`.
    pushes: u32,
}

impl QuadHeap {
    /// Empty the heap for a new search, keeping its allocations.
    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.nodes.clear();
        self.pushes = 0;
    }

    /// The root's total, which the next take returns. Reads only the hot
    /// `keys` array so a held child that beats the root avoids touching `nodes`.
    #[inline]
    pub(super) fn first_total(&self) -> Option<f32> {
        let total = self
            .keys
            .first()
            .map(|&key| f32::from_bits((key >> 32) as u32));
        debug_assert_eq!(total, self.nodes.first().map(|root| root.f_cost));
        total
    }

    /// The key of `node` pushed now, numbering the push.
    #[inline]
    fn key(&mut self, node: &AStarNode) -> u64 {
        debug_assert!(
            node.f_cost.is_finite() && node.f_cost.is_sign_positive(),
            "a corridor total orders as its bits only when finite and not negative: {}",
            node.f_cost
        );
        let push = self.pushes;
        self.pushes += 1;
        (u64::from(node.f_cost.to_bits()) << 32) | u64::from(push)
    }

    /// Insert `node`. It climbs past every parent with a larger key and is
    /// written once where it stops.
    #[inline]
    pub(super) fn push(&mut self, node: AStarNode) {
        let key = self.key(&node);
        let mut hole = self.keys.len();
        self.keys.push(key);
        self.nodes.push(node);
        let len = self.keys.len();
        let keys = &mut self.keys[..len];
        let nodes = &mut self.nodes[..len];
        while hole > 0 {
            let parent = (hole - 1) / 4;
            let parent_key = keys[parent];
            if parent_key < key {
                break;
            }
            keys[hole] = parent_key;
            nodes[hole] = nodes[parent];
            hole = parent;
        }
        keys[hole] = key;
        nodes[hole] = node;
    }

    /// Remove the entry with the smallest key.
    #[inline]
    pub(super) fn pop(&mut self) -> Option<AStarNode> {
        let first = *self.nodes.first()?;
        let last_key = self.keys.pop()?;
        let last_node = self.nodes.pop()?;
        if !self.keys.is_empty() {
            self.sift_down(last_key, last_node);
        }
        Some(first)
    }

    /// Insert `node` and remove the root, in one sift: the search takes the
    /// root this way when it costs no more than the held child. The heap
    /// must not be empty.
    #[inline]
    pub(super) fn replace_first(&mut self, node: AStarNode) -> AStarNode {
        let first = self.nodes[0];
        let key = self.key(&node);
        self.sift_down(key, node);
        first
    }

    /// Fill the root's slot with `key` and `node`: at each level the
    /// smallest child moves up while its key is smaller, and the entry is
    /// written once where it stops. The four children of a full family are
    /// compared pairwise without a branch, which a search's totals would
    /// mispredict; the last parent may have fewer.
    #[inline]
    fn sift_down(&mut self, key: u64, node: AStarNode) {
        let len = self.keys.len();
        let keys = &mut self.keys[..len];
        let nodes = &mut self.nodes[..len];
        let mut hole = 0;
        loop {
            let first = 4 * hole + 1;
            if first >= len {
                break;
            }
            let (child, child_key) = if first + 3 < len {
                let run = &keys[first..first + 4];
                let low = run[1] < run[0];
                let (a, key_a) = (
                    std::hint::select_unpredictable(low, first + 1, first),
                    std::hint::select_unpredictable(low, run[1], run[0]),
                );
                let high = run[3] < run[2];
                let (b, key_b) = (
                    std::hint::select_unpredictable(high, first + 3, first + 2),
                    std::hint::select_unpredictable(high, run[3], run[2]),
                );
                let take_b = key_b < key_a;
                (
                    std::hint::select_unpredictable(take_b, b, a),
                    std::hint::select_unpredictable(take_b, key_b, key_a),
                )
            } else {
                (first + 1..len).fold((first, keys[first]), |(best, best_key), at| {
                    if keys[at] < best_key {
                        (at, keys[at])
                    } else {
                        (best, best_key)
                    }
                })
            };
            if key < child_key {
                break;
            }
            keys[hole] = child_key;
            nodes[hole] = nodes[child];
            hole = child;
        }
        keys[hole] = key;
        nodes[hole] = node;
    }
}
