//! One original TechnoClass::RockingUpdate70B570..70BCA9 visit.
//! Explicit binary32 stores preserve branch-sensitive small rates. The AI
//! host owns eligibility/order and applies a returned C4 request afterward.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::game_entity::GameEntity;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

pub(crate) use vera20k_sim_world::sim::rocking::rocking_state::{
    RockingUpdateInputs, advance_state,
};

/// Whether [`update`] can change `entity`: it sinks, or it holds a rocking
/// state that crashes or is not at rest. A state at rest
/// ([`RockingState::at_rest`](super::RockingState::at_rest)) comes out of an ordinary visit as it went in,
/// with no damage request.
pub(crate) fn updates(entity: &GameEntity) -> bool {
    entity.sinking().is_active()
        || entity
            .rocking()
            .is_some_and(|state| entity.crash.is_crashing() || !state.at_rest())
}

/// The host runs this once at Techno6FA236, before the Foot parasite tail.
/// A true result requests the existing actual C4 receiver after this borrow.
pub(crate) fn update(
    entity: &mut GameEntity,
    object_type: &ObjectType,
    fallback: SimFixed,
    body_facing: u16,
) -> bool {
    // Native inline fields start at zero even before the first impulse.
    //70B5AE's sinking branch writes forwards from that zero state; sparse
    // Rust storage must materialize it on this first native producer.
    if entity.sinking().is_active() {
        entity.rocking_mut();
    }
    let inputs = RockingUpdateInputs {
        direct_rocker_linked: false,
        is_foot: matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        ),
        crush_slowdown: entity.foot_speed.crush_slowdown(),
        sinking: entity.sinking().is_active(),
        crashing: entity.crash.is_crashing(),
        balloon_hover: object_type.balloon_hover,
        body_facing,
        fallback: NativeF32Bits::from_bits(fallback.to_num::<f32>().to_bits()),
    };
    entity
        .rocking_if_stored_mut()
        .is_some_and(|state| advance_state(state, inputs))
}
