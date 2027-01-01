//! The GameEntity methods of `game_entity::pip_fill`.

use super::GameEntity;
use crate::rules::object_type::{ObjectType, PipScale};
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::pip_fill_state::rounded_pip_quantity;

impl GameEntity {
    /// The whole bales in this object's Storage (Techno `+0x33C`): the
    /// Miner's hold, or, without one, the SlaveLink's. Native keeps one
    /// Storage per Techno, which both the Harvest missions fill (Unit and
    /// Infantry `Mission_Harvest`) and the pips read.
    pub fn storage_bales<'a>(
        &'a self,
        miner: Option<&'a crate::sim::miner::miner_state::Miner>,
    ) -> &'a [crate::sim::miner::miner_state::CargoBale] {
        miner.map_or_else(|| self.seldom.slave.cargo(), |miner| miner.cargo())
    }

    /// Base GetPipFillLevel708C30, virtual+2B8. This reads the existing
    /// ammo, Cargo count, capture-manager and miner authorities; it creates
    /// no derived status state. The result is signed and is not capped at
    /// Type.GetPipMax716290.
    ///
    /// `controlled_count` is this controller's `GetControlledCount`
    /// (0x004722D0, the PipScale=MindControl arm's only native caller at
    /// 0x00708C88): [`crate::sim::world::Simulation::capture_effective_count`],
    /// which Phobos makes the sum of `MindControlSize=` when
    /// `MindControl.IgnoreSize=` is false. `None` reads the node count.
    pub fn techno_pip_fill_level(
        &self,
        miner: Option<&crate::sim::miner::miner_state::Miner>,
        object: &ObjectType,
        rules: &RuleSet,
        controlled_count: Option<i32>,
        capture_manager: Option<&crate::sim::capture_manager_state::CaptureManagerState>,
    ) -> i32 {
        let maximum = object.pip_max(rules);
        let (amount, denominator) = match object.pip_scale {
            PipScale::Ammo => (self.ammo().map_or(0, |ammo| ammo.current()), maximum),
            PipScale::Passengers => (
                self.passenger_role()
                    .cargo()
                    .map_or(0, |cargo| cargo.count() as i32),
                maximum,
            ),
            PipScale::MindControl => {
                let Some(manager) = capture_manager else {
                    return 0;
                };
                (controlled_count.unwrap_or_else(|| manager.count()), maximum)
            }
            PipScale::Tiberium => {
                // Storage6C9650 repeatedly truncates its four float slots to
                // an i32 accumulator and returns that integer as ST0. The
                // existing Miner and (when absent) SlaveLink store whole
                // bales. Slave harvest pushes a level and deposit takes the
                // hold; losing its master does not empty it. Raw fractional
                // or negative slots and Weeder cargo production remain
                // unavailable state. A modded infantry harvester uses the
                // same hold for reinforcement, harvest, deposit and pips.
                (self.storage_bales(miner).len() as i32, object.storage)
            }
            PipScale::None | PipScale::Power => return 0,
        };
        let quantity = rounded_pip_quantity(amount, denominator, maximum);
        //708D2D..708D4C tests the unrounded amount only when EAX is zero.
        // Positive/zero-denominator controls also take this minimum, after
        // ftol's invalid signed64 result has supplied a zero low dword.
        if quantity == 0 && amount > 0 {
            1
        } else {
            quantity
        }
    }
}
