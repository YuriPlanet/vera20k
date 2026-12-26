//! State that `auto_death` owns.

/// Phobos `TechnoExt::ShouldBeDead` (`Ext/Techno/Body.h`): the verdict the
/// owner-change hook stores ([`check_auto_death_owner_change`]) and
/// [`check_auto_death`] kills on before every other trigger
/// (`Ext/Techno/Body.Update.cpp:159-163`). Saved and hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ShouldBeDead {
    set: bool,
}

impl ShouldBeDead {
    /// Whether the next death check kills the object.
    pub const fn is_set(self) -> bool {
        self.set
    }

    /// The AutoDeath owner-change block's store
    /// (`TechnoClass_Captured_UpdateTracking @ 0x7015C9`,
    /// `Ext/House/Hooks.cpp:231-259`): its direction arms raise the flag, and
    /// its revert and transporter arms lower it again.
    pub fn record_owner_change(&mut self, dies: bool) {
        self.set = dies;
    }
}

/// Phobos `FootExt::IsOwnerChangeFromRevertOnExit` (`Ext/Foot/Body.h:27`):
/// held only across the owner change a transport exit's revert makes
/// (`Ext/Techno/Hooks.Transport.cpp:115-117`), which the AutoDeath
/// owner-change hook reads (`Ext/House/Hooks.cpp:225`). Set only around a
/// foot transport's exit revert (`sim::passenger::departure`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RevertOnExitLatch {
    held: bool,
}

impl RevertOnExitLatch {
    /// Whether the owner change under way is an exit revert's.
    pub const fn is_held(self) -> bool {
        self.held
    }

    /// Phobos `FootExt::IsOwnerChangeFromRevertOnExit` around a transport
    /// exit's `SetOwningHouse(original, false)` (`Hooks.Transport.cpp:115-117`).
    pub fn record_owner_change(&mut self, held: bool) {
        self.held = held;
    }

    /// A fixture for the two consumers of the transport-exit revert.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn held_for_test() -> Self {
        Self { held: true }
    }
}
