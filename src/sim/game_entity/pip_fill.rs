//! Base Techno GetPipFillLevel708C30, including Unit740E50's direct thunk.
//! Building44D700 overrides it for PipScale=Tiberium only: a Weeder reads the
//! House's weed storage (`0x0044D71F..0x0044D754`; no retail type sets
//! `Weeder=`) and any other building answers 0. DrawPipScalePips draws no
//! Tiberium pips for a Building (`0x00709B4E..0x00709B68`), so this base query
//! does not reproduce that override. No RNG or timers; the one state
//! write is [`ObjectSubstrate::add_storage_bales`], AddAmount on the hold the
//! Tiberium pips read.

#[cfg(test)]
use super::GameEntity;
pub use vera20k_sim_world::sim::game_entity::pip_fill_state::rounded_pip_quantity;

#[cfg(all(test, tests_sim_c_g))]
#[path = "pip_fill_tests.rs"]
mod tests;

impl crate::sim::world::ObjectSubstrate {
    /// StorageClass::AddAmount (`0x006C9690`) on the Storage that
    /// [`GameEntity::storage_bales`] reads. The Full reinforcement fill
    /// (CreateMembers `0x0065DE7B`) is its whole-hold caller.
    ///
    /// The Miner arm runs on the authoritative record; a Techno without one
    /// fills its SlaveLink instead.
    pub(crate) fn add_storage_bales(
        &mut self,
        id: u64,
        bale: crate::sim::miner::CargoBale,
        amount: u16,
    ) {
        if self.has_miner(id) {
            self.update_miner(id, |miner| miner.add_bales(bale, amount));
        } else if let Some(entity) = self.entities.get_mut(id) {
            entity.add_slave_bales(bale, amount);
        }
    }
}
