//! Authoritative body rocking: Techno70B280 impulses and70B570 updates.
//!
//! The four retained native binary32 words are the sole simulation state.
//! Keeping tiny nonzero rates matters: native damping can amplify them on the
//! next visit. Quantizing them to I16F16 first loses that gameplay branch.
//! Arithmetic uses the existing deterministic x87 numeric owners, not host
//! floating-point arithmetic. Native controls: unit_rocker_impulse.json and
//! unit_rocking_update.json. Drive/Ship slope state remains locomotor-owned.

pub mod self_destruct;

// The pure impulse/ion owners are compiled in the world crate
// (`ecs_world::sim::rocking`); re-export them so there is one
// `RockerImpulse` type for the store arms and their callers.
pub use vera20k_sim_world::sim::rocking::impulse::{RockerImpulse, apply_rocker_impulse};
pub(crate) use vera20k_sim_world::sim::rocking::ion_blast;

#[cfg(all(test, tests_sim_p_s))]
#[path = "rocking_tests.rs"]
mod rocking_tests;
// The store column (`entity_store::rocking`) is the only host of a
// rocking visit; the pure advance stays available to dry-run callers.
pub(crate) use vera20k_sim_world::sim::rocking::rocking_state::{
    RockingUpdateInputs, advance_state,
};

pub use vera20k_sim_world::sim::rocking::rocking_state::RockingState;

/// Whether Phobos stops the crash spin (`0x0070B649`, in the crash branch of
/// 70B570): a crashing Jumpjet without `TiltCrashJumpjet=` keeps the angles it
/// has. The original turns them and leaves the check to its Draw_Matrix.
pub(crate) fn phobos_stops_crash_spin(
    entities: &crate::sim::entity_store::EntityStore,
    id: u64,
    object: &crate::rules::object_type::ObjectType,
) -> bool {
    !entities.sinking_is_active(id) && !object.tilt_crash_jumpjet
        && entities.get(id).is_some_and(|entity| {
            entity.crash.is_crashing()
                && entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|locomotor| locomotor.jumpjet_runtime().is_some())
        })
}
