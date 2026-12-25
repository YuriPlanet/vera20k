//! State that `world` owns.

/// Which native `Queue_AI @ 0x00647260` body the frame tail runs. gamemd
/// selects it from GameMode through the jump table at `0x006475D8`: modes 0
/// (campaign) and 5 (skirmish) take the single-player body at `0x006474DC`;
/// modes 1..=4 call `Queue_AI_Multiplayer @ 0x006475F0`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CommandQueueRoute {
    #[default]
    SinglePlayer,
    Multiplayer,
}

/// What the Simulation's `take_looks` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedLooks {
    /// Entities stored since, or given a new owner, type or disguise.
    pub entities: crate::sim::touch_log::Touched,
    /// Anims stored since, or given a new colour remap or type.
    pub anims: crate::sim::touch_log::Touched,
}
