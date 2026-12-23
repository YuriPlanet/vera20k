//! Self-click/cursor unload admission and the aircraft deploy-key route.
//!
//! Mobile transports use `Type+0x5E0 Passengers > 0` and the aircraft unload
//! slot `0x004151E0`; garrisons use GetOccupantCount; InfantryAbsorb and
//! UnitAbsorb buildings use their native absorber flags. Buildings read Cargo
//! and Occupants separately; Building and Unit D instead use Event9; dispatch
//! owns their separate admission.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

/// A campaign can assign the player several houses through PlayerControl.
/// A civilian building takes its first occupant's house when garrisoned.
pub(super) fn controlled_garrison(
    control: &ControlProjection<'_>,
    entity: &GameEntity,
) -> bool {
    entity.category() == EntityCategory::Structure
        && !entity.passenger_role().occupants().is_empty()
        && control.can_order(entity.owner())
}

/// A mobile/field unit the player commands through a second campaign
/// `PlayerControl` house. `0x007000D3` asks `HouseClass::IsHumanPlayer`
/// (`0x0050B6F0`), which is `IsHuman || PlayerControl` in Campaign, so that
/// house's Units, Infantry and Aircraft keep the self action; cursor/click
/// then apply their category-specific deploy/unload rules (including loaded
/// transports, whose hold still gates the native Unit/Aircraft self answer).
/// Structures keep the garrison-only rule (a Bio Reactor's absorber cargo is
/// not an evacuation).
pub(super) fn controlled_field_unit(control: &ControlProjection<'_>, entity: &GameEntity) -> bool {
    matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) && control.can_order(entity.owner())
}

/// Absorber cargo keeps the literal owner comparison. Occupied garrisons,
/// loaded mobile transports and other field units can additionally be
/// ordered through campaign control, matching the `IsHumanPlayer` predicate.
pub(super) fn can_order_self(
    control: &ControlProjection<'_>,
    entity: &GameEntity,
    player: InternedId,
) -> bool {
    control.can_order_from(entity.owner(), player)
        || controlled_garrison(control, entity)
        || controlled_field_unit(control, entity)
}

/// Resolve self-click/cursor unload and the aircraft deploy key.
/// Unit transport D is handled by dispatch's separate Event9 route.
/// Structures unload their actual occupants or an absorber's Cargo;
/// mobile transports retain their passenger-count gate.
/// The same projection authorizes the transport for the cursor and the key.
pub fn unload_command(
    sim: &crate::sim::world::Simulation,
    entity: &GameEntity,
    obj: Option<&ObjectType>,
    local_owner: Option<InternedId>,
) -> Option<Command> {
    unload_command_with(sim, &sim.control_projection(), entity, obj, local_owner)
}

pub(super) fn unload_command_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    entity: &GameEntity,
    obj: Option<&ObjectType>,
    local_owner: Option<InternedId>,
) -> Option<Command> {
    let can_order = match local_owner {
        Some(owner) => can_order_self(control, entity, owner),
        None if sim.session().has_custom_control_grants() => control.can_order(entity.owner()),
        None => true,
    };
    if !can_order {
        return None;
    }
    let obj = obj?;
    let has_passengers = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| !cargo.is_empty());
    let can_unload = match entity.category() {
        // Building44731C..447358 reads independent Cargo+114 and Occupants+694.
        EntityCategory::Structure => {
            !entity.passenger_role().occupants().is_empty()
                || (obj.absorbs_passengers() && has_passengers)
        }
        EntityCategory::Unit => obj.passengers > 0 && has_passengers,
        // Aircraft417DCD..417DDA keeps Self while the hold (+0x114) holds
        // anyone, whatever Passengers=: a Carryall's cargo too.
        EntityCategory::Aircraft => has_passengers,
        EntityCategory::Infantry => false,
    };
    if !can_unload {
        return None;
    }
    Some(Command::UnloadPassengers {
        transport_id: entity.stable_id(),
    })
}
