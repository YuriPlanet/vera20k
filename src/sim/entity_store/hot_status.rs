//! Packed 8-byte hot per-frame lifecycle and status flags column owned by
//! [`super::EntityStore`].
//!
//! All fields stay private so every underlying component owner (`ObjectLifecycle`,
//! `TerminalLifetime`, `PlayfieldMembership`, `OnBridge`, `Deactivation`, and
//! warp-out transitions) keeps closed ownership while hot movement, targeting,
//! combat, AI, and presentation scans read all six flags from a single dense
//! 8-byte `Copy` register without touching the cold `GameEntity` record.
//!
//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component owner types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

pub use vera20k_sim_world::sim::entity_store::hot_status_state::HotStatus;

const _: () = {
    assert!(std::mem::size_of::<HotStatus>() == 8);
};
