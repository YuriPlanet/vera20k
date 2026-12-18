//! State that `world::world_spawn` owns.

/// Issued once by the spawn transaction. Neither the live nor the generated
/// path can build a row with an unbound identity or reuse a previous one.
pub struct SpawnIdentity {
    stable_id: u64,
    native_unique_id: i32,
    word: u16,
}

impl SpawnIdentity {
    /// The spawn transaction's identity (`world_spawn`'s only issuer): the
    /// stable id, the native unique id and the constructor word.
    pub const fn issue(stable_id: u64, native_unique_id: i32, word: u16) -> Self {
        Self {
            stable_id,
            native_unique_id,
            word,
        }
    }

    pub fn into_parts(self) -> (u64, i32, u16) {
        (self.stable_id, self.native_unique_id, self.word)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(stable_id: u64) -> Self {
        Self {
            stable_id,
            native_unique_id: 0,
            word: 0,
        }
    }
}
