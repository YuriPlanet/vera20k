//! State that `mission::authority` owns.

/// SuspendedTarCom (`TechnoClass+0x2B8`): the target
/// `TechnoClass::Override_Mission @ 0x007013A0` archives from TarCom
/// (`+0x2B4`) before the override's own target ([`Self::archive`]), and
/// `TechnoClass::Restore_Mission @ 0x007013E0` hands back to Assign_Target
/// without clearing it. A megamission retask, a team's unlink and pointer
/// expiry drop it ([`Self::clear`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SuspendedTarget {
    target: Option<crate::sim::combat::TargetKind>,
}

impl SuspendedTarget {
    /// The archived target.
    pub const fn target(self) -> Option<crate::sim::combat::TargetKind> {
        self.target
    }

    /// Override_Mission's archive of the live TarCom.
    pub fn archive(
        &mut self,
        target: Option<crate::sim::combat::TargetKind>,
        _: crate::sim::authority_tokens::NameNote,
    ) {
        self.target = target;
    }

    /// Drop the archived target.
    pub fn clear(&mut self) {
        self.target = None;
    }

    /// Install a fixture's archived target.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        self.archive(target, crate::sim::authority_tokens::NameNote::fixture());
    }
}
