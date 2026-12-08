//! Opaque native RNG cursor handoff shared across the map/simulation boundary.
//!
//! The random-map generator or resident simulation produces this move-only
//! receipt, the app transports it, and the simulation consumes it. Keeping the
//! DTO below both owners avoids making live simulation depend on the pre-play
//! generator implementation.

pub const MAPGEN_RNG_STATE_WORDS: usize = crate::util::native_random::STATE_WORDS;

/// Move-only process MapGen cursor handed to the live simulation.
///
/// Active YR seeds and advances `g_MapGenRng @ 0x00ABE890` while building a
/// random map (`FUN_00598960`), then bridge repair later draws from that same
/// object in `FUN_00598030`. The app may transport this value but cannot draw
/// from it or inspect its native state.
#[derive(Debug)]
pub struct MapGenRngContinuation {
    disabled: u8,
    words: [u32; MAPGEN_RNG_STATE_WORDS],
    index_a: usize,
    index_b: usize,
}

impl MapGenRngContinuation {
    /// Draw-free copy for an inactive fresh-load attempt. The retention owner
    /// keeps the process receipt until a successful Simulation installation;
    /// cancelled/failed attempts may discard this snapshot without losing it.
    pub fn snapshot_for_fresh_load(&self) -> Self {
        Self {
            disabled: self.disabled,
            words: self.words,
            index_a: self.index_a,
            index_b: self.index_b,
        }
    }

    pub fn from_native_parts(
        disabled: u8,
        words: [u32; MAPGEN_RNG_STATE_WORDS],
        index_a: usize,
        index_b: usize,
    ) -> Self {
        Self {
            disabled,
            words,
            index_a,
            index_b,
        }
    }

    pub fn into_native_parts(self) -> (u8, [u32; MAPGEN_RNG_STATE_WORDS], usize, usize) {
        (self.disabled, self.words, self.index_a, self.index_b)
    }
}
