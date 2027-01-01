//! Phobos `NoQueueUpToEnter` / `NoQueueUpToUnload` (Phobos
//! `Ext/Techno/Hooks.Transport.cpp` `NoQueueUpToEnterAndUnload`).
//!
//! The fast entry path replaces the vanilla enter queues for a transport
//! whose type sets `NoQueueUpToEnter`: a passenger already within
//! `NoQueueUpToEnter.BoardDistance` of its target boards in the same frame
//! instead of waiting for the normal radio/contact step. A full transport
//! cancels the priority radio link of a foot that is still on its way to it
//! (`NotifyUnlink` at `0x6F4C50`). Unloading is handled by
//! [`crate::sim::transport_unload`]; building entry lives in
//! [`crate::sim::building_entry`] and [`crate::sim::world::world_orders`].
//!
//! Residual: `DoEnterNow`'s `FrozenStill`, `SetSpeedPercentage(0.0)` and
//! `FootExt::ResetLocomotor` have no VERA counterpart. A persistent zero speed
//! would keep a passenger from moving after unloading, so the fast board uses
//! the normal boarding path's cleanup and destination reset only.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::is_ares_tunnel;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::object_location;
use crate::sim::passenger::BoardingArm;
use crate::sim::pathfinding::passability::LandType;
use crate::sim::world::{
    CallFollowUp, FrameEffects, Simulation, UninitContext, WorldMap,
};

/// Whether `building_id` requests Phobos `NoQueueUpToEnter`, before the
/// feature's Ares-tunnel exclusion. The Phobos structure-finding hooks
/// (`0x4DFB28` FindGrinder and `0x4DFC39` FindBioReactor) test this raw key to
/// skip buildings that are also Ares tunnels, so they need this narrower query.
pub(crate) fn building_no_queue_up_to_enter_requested(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    if !rules.phobos() {
        return false;
    }
    object_type_of(entities, interner, building_id, rules).is_some_and(|object| {
        object.category == ObjectCategory::Building && object.phobos_no_queue_up_to_enter(rules)
    })
}

/// Whether `building_id` is a building whose type enables
/// `NoQueueUpToEnter`. Ares tunnels are excluded, matching the feature's
/// documented scope. The per-cell and mouse-over hooks additionally require
/// `Passengers > 0`; the bio-reactor seek (`0x4DFC83`) does not, so capacity is
/// checked by the callers that need it.
pub(crate) fn building_no_queue_up_to_enter(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    building_no_queue_up_to_enter_requested(entities, interner, building_id, rules)
        && !is_ares_tunnel(entities, interner, building_id, rules)
}

/// Whether `building_id` is a building whose type enables
/// `NoQueueUpToUnload`. Ares tunnels keep their vanilla unload queue.
/// `0x44DCB1` checks only this switch before zeroing the unload delay, so the
/// helper does not require a `Passengers > 0` capacity on its own.
pub(crate) fn building_no_queue_up_to_unload(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    if !rules.phobos() || is_ares_tunnel(entities, interner, building_id, rules) {
        return false;
    }
    object_type_of(entities, interner, building_id, rules).is_some_and(|object| {
        object.category == ObjectCategory::Building && object.phobos_no_queue_up_to_unload(rules)
    })
}

fn object_type_of<'a>(
    entities: &'a crate::sim::entity_store::EntityStore,
    interner: &'a StringInterner,
    id: u64,
    rules: &'a RuleSet,
) -> Option<&'a ObjectType> {
    let entity = entities.get(id)?;
    interner.object_type(entity.type_ref(), rules)
}

fn entity_location(entities: &EntityStore, map: &WorldMap, id: u64) -> Option<DriveCoord> {
    let (entity, status) = entities.get_with_status(id)?;
    Some(object_location(
        entity,
        status.on_bridge(),
        map.resolved_terrain.as_ref(),
    ))
}

fn entity_on_water_cell(entities: &EntityStore, map: &WorldMap, id: u64) -> bool {
    let Some(location) = entity_location(entities, map, id) else {
        return false;
    };
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return false;
    };
    let (Ok(rx), Ok(ry)) = (
        u16::try_from(location.x.div_euclid(256)),
        u16::try_from(location.y.div_euclid(256)),
    ) else {
        return false;
    };
    terrain
        .cell(rx, ry)
        .is_some_and(|cell| cell.land_type == LandType::Water.as_index())
}

/// `IsCloseEnoughToEnter`: a square board distance and `CellHeight` Z band.
fn is_close_enough_to_enter(
    entities: &EntityStore,
    interner: &StringInterner,
    map: &WorldMap,
    rules: &RuleSet,
    transport_id: u64,
    passenger_id: u64,
) -> bool {
    let board_distance = object_type_of(entities, interner, transport_id, rules)
        .map_or(384, |object| object.phobos_no_queue_board_distance(rules));
    let Some(transport_location) = entity_location(entities, map, transport_id) else {
        return false;
    };
    let Some(passenger_location) = entity_location(entities, map, passenger_id) else {
        return false;
    };
    let board_distance = i64::from(board_distance);
    i64::from(transport_location.x.abs_diff(passenger_location.x)) < board_distance
        && i64::from(transport_location.y.abs_diff(passenger_location.y)) < board_distance
        && transport_location.z.abs_diff(passenger_location.z) < candidate_cell_height()
}

/// `Unsorted::CellHeight` (`+208` leptons in YR).
fn candidate_cell_height() -> u32 {
    208
}

fn passenger_size_i32(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    object_type_of(entities, interner, id, rules).map(|object| object.size as i32)
}

impl Simulation {
    /// Phobos `FootClass_Update_AfterLocomotorProcess` hook at `0x4DA8A0`.
    /// Runs after the foot's locomotor update: when the current Enter target
    /// (mission `Enter`, first radio link) or pending queue target is a
    /// `NoQueueUpToEnter` transport and the foot is close enough, it boards
    /// immediately. Otherwise, when neither side has a destination, it sends
    /// the foot toward `NearbyLocation` of the transport.
    ///
    /// Returns `true` when the passenger was put into the transport and the
    /// caller must skip the rest of this object's post-move turn.
    pub(crate) fn no_queue_after_locomotor_enter(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !rules.phobos() {
            return false;
        }
        let (target, passenger_category) = {
            let Some((passenger, hot)) = self.substrate.entities.get_with_hot(id) else {
                return false;
            };
            let mission = hot.mission().current().known();
            let target = if mission == Some(MissionType::Enter) {
                passenger.seldom.radio_contacts.slot(0)
            } else {
                passenger.pending_entry()
            };
            (target, passenger.category())
        };
        let Some(transport_id) = target.filter(|&target| target != id) else {
            return false;
        };
        let transport_eligible = {
            let Some((entity, status)) = self.substrate.entities.get_with_status(transport_id)
            else {
                return false;
            };
            entity.category() == EntityCategory::Unit
                && !status.in_limbo()
                && status.is_object_alive()
        };
        if !transport_eligible {
            return false;
        }
        let Some(transport_object) =
            object_type_of(&self.substrate.entities, &self.interner, transport_id, rules)
        else {
            return false;
        };
        if transport_object.passengers == 0 || !transport_object.phobos_no_queue_up_to_enter(rules)
        {
            return false;
        }
        if is_close_enough_to_enter(
            &self.substrate.entities,
            &self.interner,
            &self.map,
            rules,
            transport_id,
            id,
        ) {
            return matches!(
                passenger_category,
                EntityCategory::Infantry | EntityCategory::Unit
            ) && self.no_queue_enter_now(id, transport_id, rules, effects);
        }
        // Phobos runs this branch only when neither object has a destination.
        let (passenger_has_destination, transport_on_bridge, transport_has_destination) = {
            let Some(passenger) = self.substrate.entities.get(id) else {
                return false;
            };
            let Some((transport, transport_status)) =
                self.substrate.entities.get_with_status(transport_id)
            else {
                return false;
            };
            (
                passenger.navigation.nav_com().is_some(),
                transport_status.on_bridge(),
                transport.navigation.nav_com().is_some(),
            )
        };
        if !passenger_has_destination && !transport_on_bridge && !transport_has_destination {
            let Some(nearby) = techno_nearby_location(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                Some(transport_id),
                rules,
            ) else {
                return false;
            };
            let (Ok(cell_x), Ok(cell_y)) = (u16::try_from(nearby.0), u16::try_from(nearby.1))
            else {
                return false;
            };
            let _ = self.assign_destination_represented(
                id,
                Some(NavTargetRef::cell(cell_x, cell_y)),
                rules,
                effects,
            );
            self.substrate
                .call_follow_ups
                .push(CallFollowUp::QueueMission {
                    id,
                    mission: MissionType::Move,
                    commence: false,
                });
            self.apply_call_follow_ups(rules, effects);
            let now = self.session.binary_frame();
            if let Err(error) = self.substrate.mission_commence_exact(id, now) {
                log::warn!(
                    "no_queue: could not commence Move for passenger {id} toward {cell_x},{cell_y}: {error}"
                );
            }
        }
        false
    }

    /// Phobos `CanEnterNow` (`0x73758A` rewrite) followed by `DoEnterNow`.
    fn no_queue_enter_now(
        &mut self,
        passenger_id: u64,
        transport_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if self.substrate.entities.is_warped_out(transport_id)
            || self
                .substrate
                .entities
                .get_with_status(transport_id)
                .is_some_and(|(_, status)| status.on_bridge())
            || self.substrate.entities.is_offline(passenger_id)
            || self.substrate.entities.is_under_emp(passenger_id)
        {
            return false;
        }
        let Some((transport, passenger)) = self
            .substrate
            .entities
            .get(transport_id)
            .zip(self.substrate.entities.get(passenger_id))
        else {
            return false;
        };
        let transport_owner = transport.owner();
        let passenger_owner = passenger.owner();
        if !is_ally_by_object(
            Some(&self.house_alliances),
            &self.interner,
            transport_owner,
            passenger_owner,
        ) {
            return false;
        }
        if passenger.seldom.mind_control.is_mind_controlled()
            || self
                .substrate
                .entities
                .parasite(passenger_id)
                .eater()
                .is_some()
            || self
                .substrate
                .entities
                .capture_manager(passenger_id)
                .is_some_and(|manager| manager.has_any())
        {
            return false;
        }
        if entity_on_water_cell(&self.substrate.entities, &self.map, transport_id) {
            // `AmphibiousEnter` is not ported in VERA; its default is false.
            return false;
        }
        let Some(transport_object) =
            object_type_of(&self.substrate.entities, &self.interner, transport_id, rules)
        else {
            return false;
        };
        let by_size = transport_object.phobos_passengers_by_size;
        let max_size = transport_object.passengers as i32;
        let size_limit = transport_object.size_limit as i32;
        let Some(passenger_size) = passenger_size_i32(
            &self.substrate.entities,
            &self.interner,
            passenger_id,
            rules,
        ) else {
            return false;
        };
        if passenger_size > size_limit {
            return false;
        }
        let passenger_count = self
            .substrate
            .entities
            .get(transport_id)
            .map_or(0, |transport| {
                transport.passenger_role().passenger_count() as i32
            });
        let total_size = self
            .substrate
            .entities
            .get(transport_id)
            .map_or(0, |transport| {
                transport
                    .passenger_role()
                    .cargo()
                    .map_or(0, |cargo| cargo.total_size())
            });
        let predict_size = if by_size {
            total_size.wrapping_add(passenger_size)
        } else {
            passenger_count.wrapping_add(1)
        };
        let priority_link = self
            .substrate
            .entities
            .get(transport_id)
            .and_then(|transport| transport.seldom.radio_contacts.slot(0))
            .filter(|&link_id| link_id != passenger_id);
        if let Some(link_id) = priority_link {
            let link_targets_transport = self
                .substrate
                .entities
                .get(link_id)
                .and_then(|link| link.navigation.nav_com())
                == Some(NavTargetRef::object(transport_id));
            if link_targets_transport {
                let link_size =
                    passenger_size_i32(&self.substrate.entities, &self.interner, link_id, rules)
                        .unwrap_or(1);
                let reserve = if by_size { link_size } else { 1 };
                if is_close_enough_to_enter(
                    &self.substrate.entities,
                    &self.interner,
                    &self.map,
                    rules,
                    transport_id,
                    link_id,
                ) {
                    // Phobos only tests admission here; the caller still runs
                    // `DoEnterNow` when `CanEnterNow` answers true.
                    return predict_size <= max_size.wrapping_sub(reserve)
                        && self.do_enter_now(passenger_id, transport_id, rules, effects);
                }
                if predict_size > max_size.wrapping_sub(reserve) {
                    self.cancel_priority_radio_link(link_id, transport_id, rules, effects);
                }
            }
        }
        if predict_size > max_size {
            return false;
        }
        self.do_enter_now(passenger_id, transport_id, rules, effects)
    }

    /// Phobos `DoEnterNow` (`0x51A21B`/`0x73A6D1` rewrite).
    fn do_enter_now(
        &mut self,
        passenger_id: u64,
        transport_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(passenger_category) = self
            .substrate
            .entities
            .get(passenger_id)
            .map(GameEntity::category)
        else {
            return false;
        };
        let mut context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(
            transport_id,
            1,
            Some(passenger_id),
            None,
            context.reborrow(),
        );
        let arm = match passenger_category {
            EntityCategory::Infantry => BoardingArm::InfantryTransport,
            _ => BoardingArm::UnitTransport,
        };
        // Phobos DoEnterNow: Limbo/OnBridge cleanup, then SetDestination if no
        // planning nodes and QueueUpToEnter=null, then AddPassenger.
        crate::sim::passenger::board_passenger_for_no_queue_enter(
            self,
            rules,
            passenger_id,
            transport_id,
            arm,
            None,
            effects,
        )
    }

    /// Phobos `NotifyUnlink` bug-fix hook (`0x6F4C50`, `Hooks.BugFixes.cpp`)
    /// as reached from `CanEnterNow`'s `SendCommand(NotifyUnlink, transport)`.
    ///
    /// `CanEnterNow` calls `SetDestination(nullptr, true)` before sending the
    /// command. The hook therefore sees the post-setter state: once the null
    /// setter has cleared the `Destination`, its `Destination == pThis`
    /// condition is normally false, and only a setter that kept the
    /// destination can still trigger the Move conversion. When it does, the
    /// hook uses `SetDestination(cell, false)` (mode 0, keeping NavQueue).
    fn cancel_priority_radio_link(
        &mut self,
        link_id: u64,
        transport_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        // `CanEnterNow` queues `Mission::None, false` (no queued mission) and
        // clears the link's destination before sending NotifyUnlink.
        self.assign_null_destination(link_id, rules);
        self.apply_call_follow_ups(rules, effects);
        let receiver_hook_converts = {
            let Some((link, hot)) = self.substrate.entities.get_with_hot(link_id) else {
                return;
            };
            let Some(transport) = self.substrate.entities.get(transport_id) else {
                return;
            };
            matches!(
                link.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            ) && transport.category() == EntityCategory::Unit
                && !self.substrate.entities.in_limbo(link_id)
                && hot.mission().current().known() == Some(MissionType::Enter)
                && link.navigation.nav_com() == Some(NavTargetRef::object(transport_id))
                && object_type_of(&self.substrate.entities, &self.interner, transport_id, rules)
                    .is_some_and(|object| object.passengers > 0)
        };
        // `NotifyUnlink` clears the radio contact on both ends.
        if let Some(link) = self.substrate.entities.get_mut(link_id) {
            link.clear_live_contact_with(transport_id);
        }
        if let Some(transport) = self.substrate.entities.get_mut(transport_id) {
            transport.clear_live_contact_with(link_id);
        }
        if !receiver_hook_converts {
            return;
        }
        let Some((cell_x, cell_y)) = self
            .substrate
            .entities
            .get(transport_id)
            .map(|transport| (transport.position.rx(), transport.position.ry()))
        else {
            return;
        };
        let _ = self.assign_destination_keeping_queue(
            link_id,
            Some(NavTargetRef::cell(cell_x, cell_y)),
            rules,
            effects,
        );
        self.substrate
            .call_follow_ups
            .push(CallFollowUp::QueueMission {
                id: link_id,
                mission: MissionType::Move,
                commence: false,
            });
        self.apply_call_follow_ups(rules, effects);
        let now = self.session.binary_frame();
        let _ = self.substrate.mission_commence_exact(link_id, now);
    }
}
