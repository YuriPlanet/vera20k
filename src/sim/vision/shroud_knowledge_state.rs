//! State that `vision::shroud_knowledge` owns.

use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// One retained native Type Sight integer, initialized by the existing
/// production type reader. Exact zero and effective/clamped range are queries
/// of this authority, never independently stored facts. Re-entry and
/// snapshots retain the raw value (`InfantryUnlimbo51E0EF`,70AF87).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightFacts {
    range: i32,
}

impl SightFacts {
    /// Synthetic constructor prior; production stamps the actual type value.
    pub const fn new(range: u16) -> Self {
        Self {
            range: range as i32,
        }
    }

    /// The raw signed type Sight value in cells.
    pub const fn range(self) -> i32 {
        self.range
    }

    /// The type's `Sight=` is exactly 0.
    pub const fn is_zero(self) -> bool {
        self.range == 0
    }

    /// Construction's existing native-reader Type Sight value.
    pub fn stamp_type_sight(&mut self, sight: i32) {
        self.range = sight;
    }

    /// Install a fixture's range.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_vision_range_for_test(&mut self, range: u16) {
        self.range = i32::from(range);
    }
}

/// Native Foot65C/664 countdown and Techno264 sight height, one logical
/// native client per viewer. Admission release does not reset either history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SightRefreshTimers {
    initial: crate::sim::timer::CdTimer,
    by_viewer: crate::util::sparse::Sparse<SightRefreshClients>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SightRefreshClient {
    timer: crate::sim::timer::CdTimer,
    last_height: i32,
}

/// The clients by viewer. A type of this crate's own, so that it can be
/// `util::sparse`'s `SparseDefault`; it saves, hashes and compares as the map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SightRefreshClients(std::collections::BTreeMap<InternedId, SightRefreshClient>);

impl crate::util::sparse::SparseDefault for SightRefreshClients {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<SightRefreshClients> =
            std::sync::LazyLock::new(SightRefreshClients::default);
        &DEFAULT
    }
}

impl PartialEq for SightRefreshTimers {
    fn eq(&self, other: &Self) -> bool {
        self.initial == other.initial && *self.by_viewer == *other.by_viewer
    }
}

impl Eq for SightRefreshTimers {}

impl Hash for SightRefreshTimers {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.initial.hash(state);
        (*self.by_viewer).hash(state);
    }
}

impl SightRefreshTimers {
    /// `by_viewer`.
    pub fn by_viewer(&self) -> &crate::util::sparse::Sparse<SightRefreshClients> {
        &self.by_viewer
    }

    pub fn at_construction(frame: u32) -> Self {
        Self {
            initial: crate::sim::timer::CdTimer::started(frame as i32, 0),
            by_viewer: Default::default(),
        }
    }
    pub fn timer(&self, viewer: InternedId) -> crate::sim::timer::CdTimer {
        self.by_viewer
            .0
            .get(&viewer)
            .map_or(self.initial, |state| state.timer)
    }
    pub fn last_height(&self, viewer: InternedId) -> i32 {
        // Techno constructor6F2D9C initializes264 independently of sight250.
        self.by_viewer
            .0
            .get(&viewer)
            .map_or(0, |state| state.last_height)
    }
    pub fn client_mut(&mut self, viewer: InternedId) -> &mut SightRefreshClient {
        self.by_viewer
            .0
            .entry(viewer)
            .or_insert(SightRefreshClient {
                timer: self.initial,
                last_height: 0,
            })
    }
    pub fn set_last_height(&mut self, viewer: InternedId, height: i32) {
        self.client_mut(viewer).last_height = height;
    }
    pub fn reload(&mut self, viewer: InternedId, frame: u32) {
        self.client_mut(viewer).timer = crate::sim::timer::CdTimer::started(frame as i32, 15);
    }

    /// The viewer has its own countdown.
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_timer_for_test(&self, viewer: InternedId) -> bool {
        self.by_viewer.0.contains_key(&viewer)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SightRefreshClients {
    /// The clients by viewer, for fixtures.
    pub fn by_viewer_for_test(
        &self,
    ) -> &std::collections::BTreeMap<InternedId, SightRefreshClient> {
        &self.0
    }
}
