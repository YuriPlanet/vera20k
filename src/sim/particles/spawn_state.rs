//! State that `particles::spawn` owns.

/// A Techno's retained ParticleSystem link: `+0x304` the Fire system
/// FireAt6FF1A7 creates, `+0x308` the Spark system, shared by FireAt6FF1F5
/// and the Cyborg AI producer6FAEDA, `+0x314` the Railgun system
/// FireAt6FF26E creates, and a Building's `+0x30C` natural and `+0x320`
/// destroy-smoke systems. Constructor6F3231 clears them;
/// PointerExpired707AC2..707AD7 clears an exact match for either control byte.
/// The system's actual Logic/child lifetime owns expiry, not a Techno timer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct AttachedParticleSystem {
    system: Option<u64>,
}

impl crate::util::sparse::SparseDefault for AttachedParticleSystem {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AttachedParticleSystem> =
            std::sync::LazyLock::new(AttachedParticleSystem::default);
        &DEFAULT
    }
}

impl AttachedParticleSystem {
    pub const fn system(self) -> Option<u64> {
        self.system
    }

    /// The native producer stores the constructor result, including NULL.
    pub fn bind(&mut self, system: Option<u64>, _: crate::sim::authority_tokens::NameNote) {
        self.system = system;
    }

    pub fn forget(&mut self) {
        self.system = None;
    }

    /// Install a fixture's system.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, system: Option<u64>) {
        self.bind(system, crate::sim::authority_tokens::NameNote::fixture());
    }
}

/// The object's damage-Smoke `ParticleSystemClass` (`TechnoClass+0x310`).
/// The surviving ReceiveDamage postlude creates the system synchronously and
/// records it here (`maintain_damage_smoke_after_receive`); it
/// UnInits the system when health recovers above `ConditionYellow`, and
/// `TechnoClass::PointerExpired` drops the handle when the system expires
/// ([`Self::forget`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DamageSmoke {
    system: Option<u64>,
}

impl crate::util::sparse::SparseDefault for DamageSmoke {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DamageSmoke> =
            std::sync::LazyLock::new(DamageSmoke::default);
        &DEFAULT
    }
}

impl DamageSmoke {
    /// The damage smoke's particle system.
    pub fn attach(&mut self, system: u64) {
        self.system = Some(system);
    }

    /// The live system's stable id.
    pub const fn system(self) -> Option<u64> {
        self.system
    }

    /// PointerExpired's drop of the expiring system.
    pub fn forget(&mut self) {
        self.system = None;
    }

    /// Install a fixture's system.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, system: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.system = system;
    }
}
