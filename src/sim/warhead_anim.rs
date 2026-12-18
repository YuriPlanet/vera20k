//! Phobos `WHAnimRemainingCreationInterval` runtime counters.
//!
//! Phobos stores one counter on `TechnoExt` for every interval-bearing warhead
//! a Techno fires, and one on `WarheadTypeExt` for warheads with no firing
//! Techno. Both use the same gate: reset to the configured interval and create
//! when the counter is nonpositive (or the interval is below one); otherwise
//! decrement and skip this detonation.
//!
//! ## Dependency rules
//! - Part of sim/ — no render/ui/audio/net dependencies.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::sim::intern::InternedId;

/// Per-warhead-type counters for detonations whose Bullet has no live Techno
/// owner. Saved with the world and hashed when live counters are non-zero.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WarheadAnimRuntime {
    remaining: BTreeMap<InternedId, i32>,
}

impl WarheadAnimRuntime {
    /// Gate one detonation against the per-type counter.
    pub fn interval_allows(&mut self, warhead: InternedId, interval: i32) -> bool {
        // An interval below one always creates and resets to its own value;
        // dropping the entry keeps the empty map equal to Phobos' untouched
        // default counter of 0.
        if interval < 1 {
            self.remaining.remove(&warhead);
            return true;
        }
        interval_allows(self.remaining.entry(warhead).or_insert(0), interval)
    }

    /// Hash only live non-zero counters, so an untouched or reset world
    /// contributes no bytes.
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        let count = self.remaining.values().filter(|&&r| r != 0).count();
        if count == 0 {
            return;
        }
        b"phobos-warhead-anim-intervals-v1".hash(hasher);
        count.hash(hasher);
        for (warhead, &remaining) in &self.remaining {
            if remaining != 0 {
                warhead.hash(hasher);
                remaining.hash(hasher);
            }
        }
    }
}

/// One Techno's `TechnoExt::WHAnimRemainingCreationInterval`, shared by every
/// interval-bearing warhead it fires. Saved with the object and hashed when
/// live.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TechnoWarheadAnimInterval {
    remaining: i32,
}

impl TechnoWarheadAnimInterval {
    /// Gate one detonation of a positive `interval` against this counter.
    pub fn interval_allows(&mut self, interval: i32) -> bool {
        interval_allows(&mut self.remaining, interval)
    }

    /// Hash a live counter only, so an untouched Techno contributes no bytes.
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        if self.remaining != 0 {
            b"phobos-warhead-anim-techno-interval-v1".hash(hasher);
            self.remaining.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn remaining(&self) -> i32 {
        self.remaining
    }
}

#[cfg(any(test, feature = "test-support"))]
impl WarheadAnimRuntime {
    pub fn remaining_for_test(&self, warhead: InternedId) -> Option<i32> {
        self.remaining.get(&warhead).copied()
    }

    pub fn is_empty_for_test(&self) -> bool {
        self.remaining.is_empty()
    }
}

/// Shared gate used by both counter owners. A nonpositive counter creates and
/// resets; a positive one skips and decrements.
fn interval_allows(counter: &mut i32, interval: i32) -> bool {
    if interval < 1 {
        *counter = interval;
        true
    } else if *counter <= 0 {
        *counter = interval;
        true
    } else {
        *counter -= 1;
        false
    }
}

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::*;

    #[test]
    fn interval_gate_resets_creates_and_decrements() {
        let mut counter = 0;
        assert!(interval_allows(&mut counter, 0));
        assert_eq!(counter, 0);
        assert!(interval_allows(&mut counter, 2));
        assert_eq!(counter, 2);
        assert!(!interval_allows(&mut counter, 2));
        assert_eq!(counter, 1);
        assert!(!interval_allows(&mut counter, 2));
        assert_eq!(counter, 0);
        assert!(interval_allows(&mut counter, 2));
        assert_eq!(counter, 2);
        assert!(interval_allows(&mut counter, -1));
        assert_eq!(counter, -1);
    }
}
