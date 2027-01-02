//! Phobos `ScenarioExt::TransportReloaders` (`Ext/Scenario/Body.cpp:112-121,
//! 293-301`): passengers with `ReloadInTransport=yes` and `Ammo>0` that
//! entered a transport (`Ext/Techno/Hooks.Transport.cpp:78-87`). The list is
//! ordered, allows duplicate entries (each boarding pushes one), and the
//! scenario update calls `Reload()` on each surviving entry whose transport
//! is still in the logic vector.
//!
//! Also hosts the Phobos shared-ammo transfer (`TechnoExt::UpdateSharedAmmo`,
//! `Ext/Techno/Body.Update.cpp:888-916`, hook `0x6FB086` in
//! `TechnoClass::StartReloading`) and the world wrappers that run the hook
//! between an ammo write and StartReloading.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::world::Simulation;

/// The registered reloader passenger stable IDs, in registration order.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TransportReloaders {
    ids: Vec<u64>,
}

impl TransportReloaders {
    /// Every registered passenger entry, including duplicates.
    pub(crate) fn ids(&self) -> &[u64] {
        &self.ids
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// `ScenarioExt::TransportReloaders.push_back(pExt)` on boarding.
    pub(crate) fn register(&mut self, id: u64) {
        self.ids.push(id);
    }

    /// `std::remove` / `erase(remove(...))`.
    pub(crate) fn remove(&mut self, id: u64) {
        self.ids.retain(|&listed| listed != id);
    }
}

/// `TechnoExt::UpdateSharedAmmo` (`Ext/Techno/Body.Update.cpp:888-916`):
/// called at the head of `TechnoClass::StartReloading` (hook `0x6FB086`).
/// Walks the open-topped transport's cargo in order and moves one round from
/// the transport to each eligible `Ammo.Shared=yes` passenger while the
/// transport has ammo and the passenger is below its type's `Ammo=`.
pub(crate) fn update_shared_ammo(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    transport_id: u64,
) {
    if !rules.phobos() {
        return;
    }
    let Some(transport) = entities.get(transport_id) else {
        return;
    };
    let Some(transport_type) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };
    if !transport_type.ammo_shared() || !transport_type.open_topped || transport_type.ammo <= 0 {
        return;
    }
    let transport_group = transport_type.ammo_shared_group();
    let passengers: Vec<u64> = transport
        .passenger_role()
        .cargo()
        .map(|cargo| cargo.passengers().to_vec())
        .unwrap_or_default();
    for passenger_id in passengers {
        let Some(passenger) = entities.get(passenger_id) else {
            continue;
        };
        let Some(passenger_type) = interner.object_type(passenger.type_ref(), rules) else {
            continue;
        };
        if !passenger_type.ammo_shared() || passenger.ammo().is_none() {
            continue;
        }
        if transport_group >= 0 && transport_group != passenger_type.ammo_shared_group() {
            continue;
        }
        let transport_ammo = entities
            .get(transport_id)
            .and_then(|entity| entity.ammo())
            .map_or(0, |ammo| ammo.current());
        let passenger_ammo = entities
            .get(passenger_id)
            .and_then(|entity| entity.ammo())
            .map_or(i32::MAX, |ammo| ammo.current());
        if transport_ammo > 0 && passenger_ammo < passenger_type.ammo {
            if let Some(ammo) = entities
                .get_mut(transport_id)
                .and_then(GameEntity::ammo_mut)
            {
                ammo.add(-1);
            }
            if let Some(ammo) = entities
                .get_mut(passenger_id)
                .and_then(GameEntity::ammo_mut)
            {
                ammo.add(1);
            }
        }
    }
}

/// `StartReloading` with the Phobos shared-ammo hook before its full-count
/// check (`0x6FB086` precedes the type/count comparison at `0x6FB080`).
pub(crate) fn start_reloading_ammo_with_shared(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    now: i32,
) {
    update_shared_ammo(entities, interner, rules, id);
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    entity.start_reloading_ammo(object, now);
}

/// `TechnoClass::Reload` (`0x6FB010`): add the configured rounds, then
/// `StartReloading` with the shared-ammo hook.
pub(crate) fn reload_techno_ammo_with_shared(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    now: i32,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !entity.techno_ammo_reloads(object, now) {
        return;
    }
    let reloaded = entities
        .get_mut(id)
        .is_some_and(|entity| entity.reload_techno_ammo_round(object, now, rules.ares()));
    if reloaded {
        start_reloading_ammo_with_shared(entities, interner, rules, id, now);
    }
}

/// `UnitClass::Reload` (`0x736CA0`): the MobileFire clock re-anchor, the
/// round addition and `StartReloading` with the shared-ammo hook.
pub(crate) fn reload_unit_ammo_with_shared(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    now: i32,
) -> Result<(), String> {
    let Some(entity) = entities.get(id) else {
        return Ok(());
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return Ok(());
    };
    let blocks_landing = entities.flight_attitude(id).blocks_landing();
    if !entity.reload_unit_ammo_writes(
        object,
        now,
        |entity| crate::sim::movement::motion_query::is_moving(entity, blocks_landing),
    ) {
        return Ok(());
    }
    let Some(entity) = entities.get_mut(id) else {
        return Ok(());
    };
    entity.reanchor_unit_reload_for_motion(
        object,
        now,
        |entity| crate::sim::movement::motion_query::is_moving(entity, blocks_landing),
    )?;
    let reloaded = entity.reload_techno_ammo_round(object, now, rules.ares());
    if reloaded {
        start_reloading_ammo_with_shared(entities, interner, rules, id, now);
    }
    Ok(())
}

impl Simulation {
    /// Phobos `UpdateTransportReloaders` (`Ext/Scenario/Body.cpp:112-121`,
    /// called from `LogicClass_Update_BeforeAll` hook `0x55B4E1` right after
    /// `UpdateAutoDeathObjectsInLimbo`). Each entry still alive, healthy,
    /// with a transporter in logic calls the passenger's virtual `Reload()`:
    /// `UnitClass::Reload` (`0x736CA0`) for units and `TechnoClass::Reload`
    /// (`0x6FB010`) for the other foot classes.
    pub(crate) fn update_transport_reloaders(&mut self, rules: &RuleSet) {
        if !rules.phobos() || self.transport_reloaders.is_empty() {
            return;
        }
        let pending = self.transport_reloaders.ids().to_vec();
        let now = self.session.binary_frame() as i32;
        for id in pending {
            // Phobos stores `TechnoExt*` entries until the passenger's
            // destructor, LeaveTransport or type update erases them; the
            // sweep only tests the live object and leaves the list intact.
            let category =
                self.substrate
                    .entities
                    .get_in_hot_slot(id)
                    .and_then(|(slot, passenger)| {
                        (self.substrate.entities.is_object_alive(id)
                            && self.substrate.entities.health_at(slot).current() > 0
                            && passenger
                                .passenger_role()
                                .transporter()
                                .is_some_and(|transport| {
                                    self.in_logic_vector(transport)
                                        && self.substrate.entities.get(transport).is_some()
                                }))
                        .then(|| passenger.category())
                    });
            let Some(category) = category else {
                continue;
            };
            if category == EntityCategory::Unit {
                // UnitClass::Reload (`0x736CA0`) has its own MobileFire
                // re-anchor path; a failure leaves ammo unchanged like the
                // native error return.
                let _ = reload_unit_ammo_with_shared(
                    &mut self.substrate.entities,
                    &self.interner,
                    rules,
                    id,
                    now,
                );
            } else {
                reload_techno_ammo_with_shared(
                    &mut self.substrate.entities,
                    &self.interner,
                    rules,
                    id,
                    now,
                );
            }
        }
    }

    pub(crate) fn reload_unit_ammo_with_shared(
        &mut self,
        id: u64,
        rules: &RuleSet,
        now: i32,
    ) -> Result<(), String> {
        reload_unit_ammo_with_shared(&mut self.substrate.entities, &self.interner, rules, id, now)
    }
}
