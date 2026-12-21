//! Interned string handle shared by command records, rules, map and the
//! simulation.
//!
//! `InternedId` is a `Copy` newtype around `u32`; the string table and type
//! bindings stay in `sim::intern` in `vera20k-sim-base`.

use std::fmt;

/// Interned string handle — `Copy`, `Eq`, `Ord`, `Hash`. Zero-cost clones.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct InternedId(u32);

impl InternedId {
    /// Raw index, mainly for state hashing / debug.
    #[inline]
    pub fn index(self) -> u32 {
        self.0
    }

    /// Reconstruct an id from a raw index. Only valid for indices this interner
    /// produced; used to iterate the interner by position (e.g. table builds).
    #[inline]
    pub fn from_index(idx: u32) -> Self {
        Self(idx)
    }
}

impl fmt::Debug for InternedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InternedId({})", self.0)
    }
}

impl fmt::Display for InternedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}
