//! The drivers the crates above `vera20k-sim` plug into a match.

use crate::sim::commander_bridge::CommanderTickFn;
use crate::sim::ext_state::ExtDriverVTable;

/// The drivers of the crates above `vera20k-sim` that run a match: VERA AI's
/// commander think (`vera20k-sim-commander`) and the simulation module host
/// (`vera20k-sim-ext`). A world without them runs its VERA AI commanders
/// idle and cannot restore saved modules.
///
/// `vera20k_core::sim_drivers()` gives both. Every way a match starts or
/// loads passes them on: the headless scenario loader, the client's
/// `SimHost::install`, and [`StagedPlayerSave::load`], which takes them so
/// the restore can re-create the save's modules. Only `vera20k-sim`'s own
/// tests, which cannot link those crates, use [`SimDrivers::NONE`].
///
/// [`StagedPlayerSave::load`]: crate::sim::snapshot::player_restore::StagedPlayerSave::load
#[derive(Clone, Copy)]
pub struct SimDrivers {
    /// VERA AI's commander think.
    pub commander: Option<CommanderTickFn>,
    /// The simulation module host.
    pub ext: Option<&'static ExtDriverVTable>,
}

impl SimDrivers {
    /// No drivers, for `vera20k-sim`'s own tests.
    #[cfg(test)]
    pub(crate) const NONE: Self = Self {
        commander: None,
        ext: None,
    };
}
