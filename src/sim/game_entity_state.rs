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

/// The `Sparse<SlaveLink>` slot inside [`Seldom`]: the slave's master and the
/// bales it carries, which the slave manager's and miner's rules write.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SlaveSlot {
    inner: Sparse<crate::sim::slave_manager_state::SlaveLink>,
}

impl SlaveSlot {
    /// The slave's miner (`+0x6C` of its SlaveManager link), or none.
    pub fn enslave_to(&mut self, owner: Option<u64>) {
        self.inner.set_owner(owner);
    }

    /// Up to `room` bales move from the slave into `load`.
    pub fn move_bales_to(
        &mut self,
        load: &mut Vec<crate::sim::miner::miner_state::CargoBale>,
        room: usize,
    ) {
        self.inner.move_bales_to(load, room);
    }

    /// The slave's whole cargo leaves it.
    pub fn take_cargo(&mut self) -> Vec<crate::sim::miner::miner_state::CargoBale> {
        self.inner.take_cargo()
    }

    /// The master whose manager holds this slave.
    #[inline]
    pub fn owner(&self) -> Option<u64> {
        self.inner.owner()
    }

    /// The storage bales the slave carries.
    #[inline]
    pub fn cargo(&self) -> &[crate::sim::miner::miner_state::CargoBale] {
        self.inner.cargo()
    }

    /// The slave loads `amount` of `bale`.
    pub fn add_bales(&mut self, bale: crate::sim::miner::miner_state::CargoBale, amount: u16) {
        self.inner.add_bales(bale, amount);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SlaveSlot {
    /// Install a fixture's link.
    pub fn set_link_for_test(&mut self, link: crate::sim::slave_manager_state::SlaveLink) {
        *self.inner = link;
    }
}
