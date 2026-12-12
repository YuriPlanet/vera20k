//! Mission scheduler runtime state, authority, and handler substrate.
//!
//! Rules-owned selector vocabulary and immutable mission-control data live in
//! `rules::mission_data`. This module keeps the lossless runtime selectors,
//! private common fields, timers, exact verb surface, and handler state
//! machines. Compatibility re-exports preserve the established
//! `sim::mission` paths without creating a second data owner.
//!
//! Depends on `rules/` for static mission data and otherwise remains in
//! `sim/` — never render/ui/audio/net.

pub mod authority;
pub(crate) mod capture;
pub mod concrete_effects;
pub use vera20k_sim_world::sim::mission::control;
pub(crate) mod eaten;
pub(crate) mod enter;
pub use vera20k_sim_world::sim::mission::leaf;
pub(crate) mod mega_mission;
pub(crate) mod readiness;
pub(crate) mod rescue;
pub mod retask;
pub(crate) mod retreat;
pub use vera20k_sim_world::sim::mission::state;
pub use vera20k_sim_world::sim::mission::timer;
pub use vera20k_sim_world::sim::mission::verb;

pub use vera20k_sim_world::sim::mission::{
    MISSION_COUNT, MISSION_STUB_FRAMES, MissionCom, MissionControl, MissionControlEntry,
    MissionDispatchTimer, MissionId, MissionLeafState, MissionTimer, MissionType,
};
