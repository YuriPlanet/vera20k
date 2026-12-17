//! State that `game_entity` owns.

use crate::util::sparse::Sparse;

/// The [`crate::sim::radio::Tether`] latch inside [`Seldom`]: [`Self::partner`]
/// reads it and the radio tether rules write it ([`Self::attach`],
/// [`Self::release`], [`Self::forget`]).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TetherSlot {
    inner: crate::sim::radio::Tether,
}

impl TetherSlot {
    /// A tether to `partner` sets the latch.
    pub fn attach(&mut self, partner: u64) {
        self.inner.attach(partner);
    }

    /// The tether releases.
    pub fn release(&mut self) {
        self.inner.release();
    }

    /// The partner `expired` left the game.
    pub fn forget(&mut self, expired: u64) {
        self.inner.forget(expired);
    }

    /// The partner whose tether set the latch, while it is set.
    #[inline]
    pub const fn partner(self) -> Option<u64> {
        self.inner.partner()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, partner: Option<u64>) {
        self.inner.set_for_test(partner);
    }
}

/// The `Sparse<AttachedParticleSystem>` slot inside [`Seldom`]: [`Self::system`]
/// reads it and [`Self::bind`] writes it, with the token that notes the change.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ParticleSystemSlot {
    inner: Sparse<crate::sim::particles::spawn_state::AttachedParticleSystem>,
}

impl ParticleSystemSlot {
    /// The slot binds `system`, or clears.
    pub fn bind(&mut self, system: Option<u64>, note: crate::sim::authority_tokens::NameNote) {
        self.inner.bind(system, note);
    }

    /// `inner`.
    pub fn inner(&self) -> &Sparse<crate::sim::particles::spawn_state::AttachedParticleSystem> {
        &self.inner
    }

    #[inline]
    pub fn system(&self) -> Option<u64> {
        self.inner.system()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, system: Option<u64>) {
        self.inner.set_for_test(system);
    }
}
