//! State that `slave_manager` owns.

use crate::sim::miner::miner_state::CargoBale;

/// The link to the master, plus the storage of objects without a
/// [`crate::sim::miner::Miner`]. Modded infantry with a miner record
/// keep their cargo in that record. Only a save made before the storage
/// fix can leave surplus ore on the link until the next deposit.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlaveLink {
    owner: Option<u64>,
    cargo: Vec<CargoBale>,
}

impl crate::util::sparse::SparseDefault for SlaveLink {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<SlaveLink> =
            std::sync::LazyLock::new(SlaveLink::default);
        &DEFAULT
    }
}

impl SlaveLink {
    /// SlaveOwner: the master whose manager holds this slave.
    pub fn owner(&self) -> Option<u64> {
        self.owner
    }

    pub fn set_owner(&mut self, owner: Option<u64>) {
        self.owner = owner;
    }

    /// The Storage levels the slave carries, in the order it cut them.
    pub fn cargo(&self) -> &[CargoBale] {
        &self.cargo
    }

    /// [`crate::sim::miner::add_amount`] on this hold: the slave's harvest
    /// and [`crate::sim::world::ObjectSubstrate::add_storage_bales`].
    pub fn add_bales(&mut self, bale: CargoBale, amount: u16) {
        crate::sim::miner::miner_state::add_amount(&mut self.cargo, bale, amount);
    }

    pub fn move_bales_to(&mut self, load: &mut Vec<CargoBale>, room: usize) {
        load.extend(self.cargo.drain(..room.min(self.cargo.len())));
    }

    pub fn take_cargo(&mut self) -> Vec<CargoBale> {
        std::mem::take(&mut self.cargo)
    }

    /// A slave of `master` carrying `cargo`, for fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(master: Option<u64>, cargo: Vec<CargoBale>) -> Self {
        Self {
            owner: master,
            cargo,
        }
    }
}
