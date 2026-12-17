//! State that `spawn_manager` owns.

/// A spawned child's SpawnOwner, `TechnoClass+0x2D4`: the object whose
/// spawn manager holds the child. The manager's launch sets it
/// (`0x006B7947`); `TechnoClass::PointerExpired` drops it when that owner
/// expires, whatever the control (`0x007077EE..0x007077FD`,
/// [`Self::forget`]). Kill credit and the "do not self-RTB" gate read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SpawnOwner {
    owner: Option<u64>,
}

impl SpawnOwner {
    /// The spawner that launched the object.
    pub fn launched_by(&mut self, owner: u64) {
        self.owner = Some(owner);
    }

    /// The owner's stable id.
    pub const fn owner(self) -> Option<u64> {
        self.owner
    }

    /// PointerExpired's drop of an expiring owner.
    pub fn forget(&mut self) {
        self.owner = None;
    }

    /// Install a fixture's owner.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, owner: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.owner = owner;
    }
}
