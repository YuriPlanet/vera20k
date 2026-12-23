//! State that `temporal` owns.

use serde::{Deserialize, Serialize};

/// One `TemporalClass`, owned by the attacker that fires it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalLink {
    /// `+0x28` the object being warped.
    target: Option<u64>,
    /// `+0x40` the attacker whose link precedes this one on the target.
    prev: Option<u64>,
    /// `+0x44` the attacker whose link follows.
    next: Option<u64>,
    /// `+0x48` the warp left; read on the chain head only.
    warp_remaining: i32,
}

impl TemporalLink {
    /// A fixture's link.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        target: Option<u64>,
        prev: Option<u64>,
        next: Option<u64>,
        warp_remaining: i32,
    ) -> Self {
        Self {
            target,
            prev,
            next,
            warp_remaining,
        }
    }

    /// A fixture's link with `warp_remaining` left.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_remaining(mut self, warp_remaining: i32) -> Self {
        self.warp_remaining = warp_remaining;
        self
    }

    /// `+0x28` the object being warped.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// `+0x40` the attacker whose link precedes this one.
    pub fn prev(&self) -> Option<u64> {
        self.prev
    }

    /// `+0x44` the attacker whose link follows.
    pub fn next(&self) -> Option<u64> {
        self.next
    }

    /// `+0x48` the warp left.
    pub fn warp_remaining(&self) -> i32 {
        self.warp_remaining
    }

    /// The link warps `target`.
    pub fn warp(&mut self, target: u64) {
        self.target = Some(target);
    }

    /// The link lets its target go.
    pub fn drop_target(&mut self) {
        self.target = None;
    }

    /// `remaining` warp is left.
    pub fn run_warp(&mut self, remaining: i32) {
        self.warp_remaining = remaining;
    }

    /// `0x0071B0D1..0x0071B0E4`: the link goes in after `prev`, before `next`.
    pub fn insert_after(&mut self, prev: u64, next: Option<u64>) {
        self.prev = Some(prev);
        self.next = next;
    }

    /// The link that follows this one.
    pub fn relink_next(&mut self, next: Option<u64>) {
        self.next = next;
    }

    /// The link that precedes this one.
    pub fn relink_prev(&mut self, prev: Option<u64>) {
        self.prev = prev;
    }

    /// The link leaves its chain: no target, neighbours or order.
    pub fn unlink(&mut self) {
        self.target = None;
        self.next = None;
        self.prev = None;
    }
}

/// An object's Temporal state: its own link when it fires a Temporal weapon,
/// and the head of the chain warping it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalState {
    /// `TechnoClass+0x274` TemporalImUsing.
    link: Option<Box<TemporalLink>>,
    /// `TechnoClass+0x278` TemporalTargetingMe: the chain head's attacker.
    head: Option<u64>,
}

pub const DEFAULT_TEMPORAL_STATE: TemporalState = TemporalState {
    link: None,
    head: None,
};

impl crate::util::sparse::SparseDefault for TemporalState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_TEMPORAL_STATE
    }
}

impl TemporalState {
    /// Install a fixture's chain head.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_head_for_test(&mut self, head: Option<u64>) {
        self.head = head;
    }

    /// A fresh object's state: a link when its weapon fires a Temporal
    /// warhead, and no chain warping it.
    pub fn constructed(fires_temporal: bool) -> Self {
        Self {
            link: fires_temporal.then(Box::<TemporalLink>::default),
            head: None,
        }
    }

    /// This object's own link, when it fires a Temporal weapon.
    pub fn link(&self) -> Option<&TemporalLink> {
        self.link.as_deref()
    }

    /// The link this object fires, for the chain walk's rewrites.
    pub fn link_mut(&mut self) -> Option<&mut TemporalLink> {
        self.link.as_deref_mut()
    }

    /// The link leaves this object, as when it moves to an IFV.
    pub fn take_link(&mut self) -> Option<Box<TemporalLink>> {
        self.link.take()
    }

    /// The object takes over `link`.
    pub fn install_link(&mut self, link: Box<TemporalLink>) {
        self.link = Some(link);
    }

    /// `head` heads the chain warping this object (`+0x278`).
    pub fn warp_under(&mut self, head: u64) {
        self.head = Some(head);
    }

    /// No chain warps this object any more.
    pub fn clear_head(&mut self) {
        self.head = None;
    }

    /// Whether an erase chain currently targets this object (`Techno+278`).
    pub fn is_warped(&self) -> bool {
        self.head.is_some()
    }

    /// `TechnoClass+0x278`: the attacker heading the chain warping this
    /// object.
    pub fn chain_head(&self) -> Option<u64> {
        self.head
    }

    /// `vtable+0x1DC` (`0x0070C5D0`): a link that holds a target.
    pub fn is_warping_someone(&self) -> bool {
        self.warp_target().is_some()
    }

    /// The object this one is warping.
    pub fn warp_target(&self) -> Option<u64> {
        self.link.as_ref().and_then(|link| link.target)
    }

    /// `TechnoClass+0x274` is set.
    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    /// `TemporalClass+0x48 WarpRemaining` on this object's own link.
    pub fn warp_remaining(&self) -> Option<i32> {
        self.link.as_ref().map(|link| link.warp_remaining)
    }

    /// Every object id this state names, for the snapshot reference check.
    pub fn references(&self) -> impl Iterator<Item = u64> + '_ {
        self.head.into_iter().chain(
            self.link
                .iter()
                .flat_map(|link| link.target.into_iter().chain(link.prev).chain(link.next)),
        )
    }

    /// A target warped by `head`, for fixtures outside this module.
    #[cfg(any(test, feature = "test-support"))]
    pub fn warped_by_for_test(head: u64) -> Self {
        Self {
            link: None,
            head: Some(head),
        }
    }
}
