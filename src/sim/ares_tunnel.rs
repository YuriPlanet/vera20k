//! Ares 3.0 building tunnels (`Enum/TunnelTypes.cpp`,
//! `Ext/Building/Hooks.Tunnels.cpp`).
//!
//! A BuildingType with `Tunnel=` names a `[TunnelTypes]` entry
//! (`rules::ares_building_type`). Every House holds one network per entry
//! (HouseExt Tunnels, `+0x64`, created by `HouseExt::GetTunnel @
//! 10021560`): the Feet inside, in entry order. A Foot that walks into any
//! tunnel building enters the network and is limboed; it leaves from any
//! other building of the same type, last in first out.
//!
//! - Entry: CAN_LOAD's tunnel arm (`100174E0`, hook `0x43C326`,
//!   `sim::radio::receive::can_load`), DOCK_NOW's ROGER (`100176B0`, hook
//!   `0x43C716`), the Infantry and Unit arrival arms (`10017760`, hook
//!   `0x51A2AD`; `10017870`, hook `0x73A23F`; `sim::movement::per_cell`),
//!   the Unit cell entry and destination arms (`100177F0`, hook `0x73F606`;
//!   `10017830`, hook `0x741CE5`) and the Infantry enter cursor
//!   (`100176E0`, hook `0x51ED8E`, `world_orders`).
//! - Exit: the building's Unload mission (`100174A0`, hook `0x44D8A7`,
//!   `transport_unload::ares_tunnel_unload_one`) after the self click
//!   (`100173A0`, hook `0x44731C`).
//! - The last entrance: its destruction (`10017350`, hook `0x442DF2`) or
//!   erasure (`100177B0`, hook `0x71A995`) kills the network; its sale
//!   (`100173E0`, hook `0x44A37F`) puts every member out.
//!
//! The networks are saved and hashed. A Foot that leaves play while inside
//! is dropped from its network (`TunnelData::InvalidatePointer @
//! 100091E0`).

use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{
    ConcealOutcome, FrameEffects, PlacementEvidence, RevealRequest, SimSoundEvent, Simulation,
    UninitContext,
};

/// One House's network of one tunnel type (TunnelData, `0x10` bytes): its
/// members in entry order (`Vector`). MaxCap (`+0xC`) is the type's
/// `Passengers`, read from the rules when asked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct TunnelNetwork {
    house: InternedId,
    tunnel: usize,
    members: Vec<u64>,
}

/// Every House's tunnel networks (HouseExt `+0x64`), in creation order.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AresTunnels {
    networks: Vec<TunnelNetwork>,
}

impl AresTunnels {
    /// The members of `house`'s network of type `tunnel`, in entry order.
    pub(crate) fn members(&self, house: InternedId, tunnel: usize) -> &[u64] {
        self.networks
            .iter()
            .find(|network| network.house == house && network.tunnel == tunnel)
            .map_or(&[], |network| &network.members)
    }

    fn network_mut(&mut self, house: InternedId, tunnel: usize) -> &mut Vec<u64> {
        let index = match self
            .networks
            .iter()
            .position(|network| network.house == house && network.tunnel == tunnel)
        {
            Some(index) => index,
            None => {
                self.networks.push(TunnelNetwork {
                    house,
                    tunnel,
                    members: Vec::new(),
                });
                self.networks.len() - 1
            }
        };
        &mut self.networks[index].members
    }

    /// `Vector.push_back`.
    fn push(&mut self, house: InternedId, tunnel: usize, foot: u64) {
        self.network_mut(house, tunnel).push(foot);
    }

    /// `Vector.back()` then `pop_back()`.
    pub(crate) fn pop(&mut self, house: InternedId, tunnel: usize) -> Option<u64> {
        self.network_mut(house, tunnel).pop()
    }

    /// `TunnelData::InvalidatePointer @ 100091E0` over every network
    /// (HouseExt::InvalidatePointer, inlined in `100052B0`).
    pub(crate) fn forget(&mut self, foot: u64) {
        for network in &mut self.networks {
            if let Some(index) = network.members.iter().position(|&member| member == foot) {
                network.members.remove(index);
            }
        }
    }

    /// Folded only while a network holds a Foot, so other worlds hash as
    /// before.
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        let mut held = self
            .networks
            .iter()
            .filter(|network| !network.members.is_empty())
            .peekable();
        if held.peek().is_some() {
            std::hash::Hash::hash(b"ares-tunnels-v1", hasher);
            for network in held {
                std::hash::Hash::hash(network, hasher);
            }
        }
    }
}

/// `BuildingTypeExt::GetTunnel @ 1000D740`'s type test: the
/// `[TunnelTypes]` index of `building`'s `Tunnel=`, when it names one.
pub(crate) fn ares_tunnel_type(
    entities: &EntityStore,
    interner: &StringInterner,
    building: u64,
    rules: &RuleSet,
) -> Option<usize> {
    let entity = entities.get(building)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let tunnel = interner
        .object_type(entity.type_ref(), rules)?
        .building_type_ext()
        .tunnel?;
    rules
        .ares_building_globals()
        .tunnel_max_cap(tunnel)
        .map(|_| tunnel)
}

/// Whether Ares plays in this game and `building_id` is one of its
/// `[TunnelTypes]` buildings. Ares tunnel data is read in the Ares form
/// (`RuleSet::ares_form`), the same gate the tunnel production paths use.
pub(crate) fn is_ares_tunnel(
    entities: &EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    rules.ares_form() && ares_tunnel_type(entities, interner, building_id, rules).is_some()
}

/// CAN_LOAD's tunnel capacity test (`10017617`): MaxCap, read unsigned,
/// holds one more member of `house`'s network.
pub(crate) fn ares_tunnel_has_room(
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    house: InternedId,
    tunnel: usize,
    rules: &RuleSet,
) -> bool {
    let max_cap = rules
        .ares_building_globals()
        .tunnel_max_cap(tunnel)
        .unwrap_or(0);
    (max_cap as u32) >= ares_tunnels.members(house, tunnel).len() as u32 + 1
}

impl Simulation {
    /// The self click's unload rung (`100173A0`, hook `0x44731C`): a tunnel
    /// building whose owner's network of its type holds a Foot offers the
    /// unload action.
    pub fn ares_tunnel_offers_unload(&self, building: u64, rules: &RuleSet) -> bool {
        ares_tunnel_offers_unload(
            &self.substrate.entities,
            &self.interner,
            &self.ares_tunnels,
            building,
            rules,
        )
    }
}

/// The self click's unload rung (`100173A0`, hook `0x44731C`): a tunnel
/// building whose owner's network of its type holds a Foot offers the
/// unload action.
pub fn ares_tunnel_offers_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    building: u64,
    rules: &RuleSet,
) -> bool {
    let Some(tunnel) = ares_tunnel_type(entities, interner, building, rules) else {
        return false;
    };
    entities
        .get(building)
        .is_some_and(|entity| !ares_tunnels.members(entity.owner(), tunnel).is_empty())
}

impl Simulation {
    /// The tunnel arm of TechnoExt::GetPassengerPips (`10044C90`): for a
    /// tunnel `building`, its type's MaxCap and the members of its owner's
    /// network of that type, in entry order.
    pub fn ares_tunnel_pip_contents(
        &self,
        building: u64,
        rules: &RuleSet,
    ) -> Option<(i32, &[u64])> {
        ares_tunnel_pip_contents(
            &self.substrate.entities,
            &self.interner,
            &self.ares_tunnels,
            building,
            rules,
        )
    }
}

/// The tunnel arm of TechnoExt::GetPassengerPips (`10044C90`): for a
/// tunnel `building`, its type's MaxCap and the members of its owner's
/// network of that type, in entry order.
pub fn ares_tunnel_pip_contents<'w>(
    entities: &'w EntityStore,
    interner: &'w StringInterner,
    ares_tunnels: &'w crate::sim::ares_tunnel::AresTunnels,
    building: u64,
    rules: &RuleSet,
) -> Option<(i32, &'w [u64])> {
    let tunnel = ares_tunnel_type(entities, interner, building, rules)?;
    let owner = entities.get(building)?.owner();
    let max_cap = rules.ares_building_globals().tunnel_max_cap(tunnel)?;
    Some((max_cap, ares_tunnels.members(owner, tunnel)))
}

/// `TunnelData::CanEnterTunnel @ 100097D0` up to its EnterTunnel: `foot`
/// asks `building` CAN_LOAD (RadioCommand QueryCanEnter). Answers whether
/// it said ROGER, on which the caller enters the network
/// ([`Simulation::ares_enter_tunnel`]).
pub(crate) fn ares_can_enter_tunnel(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    binary_frame: u32,
    foot: u64,
    building: u64,
    rules: &RuleSet,
) -> bool {
    crate::sim::radio::transmit_object_message(
        substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        binary_frame,
        lifecycle_test_events,
        foot,
        building,
        crate::sim::radio::RadioMessage::CanEnter,
        crate::sim::radio::RadioPayload::default(),
        rules,
    ) == crate::sim::radio::RadioResponse::Roger
}

impl Simulation {
    /// `TunnelData::EnterTunnel @ 10009000`, on CanEnterTunnel's ROGER
    /// ([`ares_can_enter_tunnel`]): `foot` enters `house`'s network of
    /// type `tunnel`. The Foot drops its focus
    /// (ArchiveTarget), its mission tick count (`+0xC4`) and gattling spin
    /// and its captor, the tunnel type's `EnterTransportSound=` plays at the
    /// building's coordinates, and the Foot is limboed (which also BREAKs
    /// its contacts and conceals it) and appended to the network; a Unit
    /// also aborts its motion.
    ///
    /// Answers whether it went in.
    ///
    /// RESIDUAL: native clears OnBridge before Limbo; VERA clears it after,
    /// as [`crate::sim::passenger::board_passenger`] does (see there).
    pub(crate) fn ares_enter_tunnel(
        &mut self,
        foot: u64,
        building: u64,
        house: InternedId,
        tunnel: usize,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(category) = self
            .substrate
            .entities
            .get_mut_with_mission(foot)
            .map(|(entity, mission)| {
                entity.set_archive_target(None);
                mission.clear_ai_counter();
                if let Some(gattling) = entity.gattling_if_stored_mut() {
                    gattling.set_value(0);
                    gattling.set_stage(0);
                }
                entity.category()
            })
        else {
            return false;
        };
        if let Some(controller) = self
            .substrate
            .entities
            .get(foot)
            .and_then(|entity| entity.seldom.mind_control.controller())
        {
            self.free_unit(controller, foot, rules, registry, effects);
        }
        let sound = self
            .substrate
            .entities
            .get_with_status(building)
            .and_then(|(entity, status)| {
                let sound = self
                    .object_type(entity.type_ref(), rules)?
                    .enter_transport_sound
                    .as_deref()
                    .map(|name| rules.sound_name(name))?;
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    entity,
                    status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                );
                Some((sound, coords))
            });
        if let Some((sound, coords)) = sound {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                sound,
                crate::sim::anim_class::AnimWorldCoord {
                    x: coords.x,
                    y: coords.y,
                    z: coords.z,
                },
            ));
        }
        let context = UninitContext::new(rules).with_effects(effects);
        if self.techno_limbo_with_context(foot, context) != ConcealOutcome::Concealed {
            return false;
        }
        if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(foot) {
            status.on_bridge_mut().store(false);
            if category == EntityCategory::Unit {
                // AbortMotion (vt+0x4C0).
                entity.navigation.stop_moving();
            }
        }
        self.ares_tunnels.push(house, tunnel, foot);
        true
    }
}

/// Whether `building` is the last entrance of its owner's network of
/// type `tunnel`: no other building of that House (House+0x68) with the
/// same type index is alive, out of limbo and neither being built nor
/// sold (`IsLastEntrance @ 10009220`, inlined in `100093C0`).
fn ares_is_last_tunnel_entrance(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    building: u64,
    tunnel: usize,
    rules: &RuleSet,
) -> bool {
    let Some(owner) = entities.get(building).map(|entity| entity.owner()) else {
        return true;
    };
    let Some(buildings) = houses
        .get(&owner)
        .map(|state| state.base_projection().buildings())
    else {
        return true;
    };
    !buildings.iter().any(|&other| {
        other != building
            && entities.get_with_hot(other).is_some_and(|(_, hot)| {
                hot.is_alive()
                    && !hot.status().in_limbo()
                    && !matches!(
                        hot.mission().current().known(),
                        Some(MissionType::Construction | MissionType::Selling)
                    )
            })
            && ares_tunnel_type(entities, interner, other, rules) == Some(tunnel)
    })
}

impl Simulation {
    /// `TunnelData::KillFootsIfLastTunnel @ 100093C0` for `building`'s
    /// owner's network of its type, from its destruction (SpawnSurvivors,
    /// `10017350`, hook `0x442DF2`, `killer` its C4 planter) and its
    /// erasure (`100177B0`, hook `0x71A995`, `killer` the erasing Techno):
    /// when it was the last entrance, every member, last first, leaves its
    /// Team (`LiberateMember(-1, false)`), records its kill by `killer` and
    /// is UnInit.
    pub(crate) fn ares_kill_tunnel_feet_if_last(
        &mut self,
        building: u64,
        killer: Option<u64>,
        mut context: UninitContext<'_>,
    ) {
        let rules = context.rules();
        let Some(tunnel) =
            ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
        else {
            return;
        };
        let Some(owner) = self
            .substrate
            .entities
            .get(building)
            .map(|entity| entity.owner())
        else {
            return;
        };
        if self.ares_tunnels.members(owner, tunnel).is_empty()
            || !ares_is_last_tunnel_entrance(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                building,
                tunnel,
                rules,
            )
        {
            return;
        }
        while let Some(foot) = self.ares_tunnels.pop(owner, tunnel) {
            let placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                foot,
                false,
            );
            self.apply_call_follow_ups(rules, context.effects());
            self.record_kill_and_uninit(foot, killer, context.reborrow());
        }
    }

    /// The sale's tunnel arm (`100173E0`, hook `0x44A37F`, before the
    /// absorbed passengers): when `building` is the last entrance, every
    /// member is put out by `TunnelData::PlaceOne @ 10009810`, last first:
    /// unlimboed on the building's Location cell under the IKnowWhatImDoing
    /// latch, facing the building's rounded DirType
    /// (`((facing >> 7) + 1) >> 1`), then scattered from no coordinate
    /// (`Scatter(Empty, true, false)`). PlaceOne ignores the foundation cell
    /// its caller passes and always succeeds, so `KillOne` never runs here.
    pub(crate) fn ares_sell_tunnel(
        &mut self,
        building: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(tunnel) =
            ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
        else {
            return;
        };
        let now = self.session.binary_frame();
        let Some((owner, cell, z, facing, on_bridge)) = self
            .substrate
            .entities
            .get_with_status(building)
            .zip(self.substrate.entities.body_facing_dir(building, now))
            .map(|((entity, status), facing)| {
                (
                    entity.owner(),
                    (entity.position.rx(), entity.position.ry()),
                    entity.position.z(),
                    facing,
                    status.on_bridge(),
                )
            })
        else {
            return;
        };
        if !ares_is_last_tunnel_entrance(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            building,
            tunnel,
            rules,
        ) {
            return;
        }
        while let Some(&foot) = self.ares_tunnels.members(owner, tunnel).last() {
            if let Some(status) = self.substrate.entities.status_mut(foot) {
                status.on_bridge_mut().store(on_bridge);
            }
            let position = crate::sim::passenger::exit_cell_position(
                &self.substrate.entities,
                foot,
                cell.0,
                cell.1,
                z,
            );
            let _ = self.try_reveal_entity_with_context(
                foot,
                RevealRequest {
                    position,
                    placement: PlacementEvidence::MarkSucceeded,
                    logic_eligible: true,
                },
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some(facing)),
            );
            let _ = self.scatter(
                foot,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            );
            self.ares_tunnels.pop(owner, tunnel);
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_tunnel_tests.rs"]
mod tests;
