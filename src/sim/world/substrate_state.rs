//! State that `world::substrate` owns.

use crate::sim::entity_store::EntityStore;
use serde::{Deserialize, Serialize};
use std::hash::Hash;

/// Monotonic per-instance id source (never reused). Each spawned object draws
/// the next value, so a stale reference degrades to `None` rather than
/// aliasing a reused slot. The sole mutator is `allocate`. Serialized + hashed
/// at its `ObjectSubstrate` field like `EnterOrderCounter`: the transparent
/// newtype is byte- and hash-identical to the bare `u64` it replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StableIdCursor(u64);

impl StableIdCursor {
    /// Fresh cursor. Starts at 1; 0 is the reserved sentinel.
    pub const fn new() -> Self {
        Self(1)
    }

    /// Next value `allocate` hands out.
    pub const fn peek(self) -> u64 {
        self.0
    }

    /// Sole stable-ID allocator, also used while a constructor borrows the
    /// map and other disjoint substrate fields. Native numeric IDs have their
    /// separate Scenario cursor; every Rust object shares this namespace.
    pub fn allocate(&mut self, entities: &EntityStore) -> u64 {
        let id = self.0;
        // Fixtures may insert entities directly without advancing the cursor.
        #[cfg(any(test, feature = "test-support"))]
        let id = {
            let mut id = id;
            while entities.contains(id) {
                id += 1;
            }
            id
        };
        #[cfg(not(any(test, feature = "test-support")))]
        debug_assert!(!entities.contains(id), "stable id {id} is already live");
        self.0 = id.saturating_add(1);
        id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, next: u64) {
        self.0 = next;
    }
}
