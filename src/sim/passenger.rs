//! Passenger/transport system — boarding, unloading, and cargo tracking.
//!
//! Handles infantry entering transports (Passengers>0), building garrisons
//! (CanBeOccupied=yes), IFV weapon swapping (Gunner=yes), and passenger
//! death on transport destruction. Vehicle/aircraft unloading is the Unload
//! mission handler in `crate::sim::transport_unload`, and a garrison's is the
//! building's own Unload mission (`BuildingClass::Mission_Unload`). The private
//! departure module owns cargo-head removal and complete retry restoration for
//! vehicles, landed aircraft and paradrops.
//!
//! ## Original engine reference
//! CargoClass at Foot+0x114 holds a count and head at +0x118; cargo members
//! follow their Foot+0x30 link. This owner's Vec keeps that same head order.
//! Building garrisons use a separate append-order occupants vector.
//!
//! ## The way aboard: RNG draws, timer writes and detaches
//! An Enter order, team script action 14 and the Bio Reactor seek all take
//! this one route; each step lists what it writes.
//! - Order admission: the click's passenger rows
//!   ([`crate::sim::world::Simulation::entry_click_action`]), which ask the
//!   carrier's CAN_LOAD and send nothing; no writes.
//! - The Infantry setter's Enter radio arm (`0x0051AC51..0x0051AD0F`): a
//!   busy Unit or Building becomes his pending entry (`+0x500`), his
//!   ArchiveTarget is cleared and Foot's setter takes NULL; a free Techno
//!   is sent HELLO (a contact both ways) and DOCKING, and any answer but
//!   ROGER or DOCKING BREAKs it (both ways).
//! - The Unit setter: a transport whose first contact is an infantryman
//!   BREAKs it when sent to a Techno it holds no contact with
//!   (`0x00741AD1..0x00741B22`); its Enter arm parks a Unit or `UnitAbsorb=`
//!   target in `+0x500` with the ArchiveTarget cleared (`0x00741C4F..
//!   0x00741CCC`, `0x00741CE5..0x00741D0D`).
//! - Every class setter call that takes a destination writes Foot's
//!   movement timers `+0x640` and `+0x668` and clears `+0x6B7`
//!   (`0x004D96C2..0x004D9707`).
//! - A transport's DOCKING (`0x007377D8..0x00737A95`): one with no contact
//!   HELLOs the sender; on Water or across zones it takes the sender as its
//!   destination (its setter's writes) and answers DOCKING; otherwise it asks
//!   NEED_TO_MOVE and sends MOVE_HERE with itself. The sender's Foot
//!   receiver (`0x004D9139`) answers ALREADY_THERE in the transport's cell;
//!   elsewhere it may queue Move (Guard with nothing queued), commences a
//!   queued Enter when ready, gives the transport to its own class setter
//!   (that setter's writes) and writes its UpdateTimer `{Frame, 0}`
//!   (`0x004D91F1`). Mission_Enter's dispatch epilogue overwrites that
//!   timer; at order time (the Infantry setter's DOCKING) it stands. A
//!   MOVE_HERE not answered ROGER makes the transport BREAK the sender
//!   (`0x00737A7F`), and it still answers ROGER.
//! - Mission_Enter (`0x004D9290`), each dispatch: DOCKING to Contacts[0] or
//!   the ArchiveTarget, and on any answer but ROGER, untethered, BREAK and
//!   idle (Guard or AreaGuard queued); with neither, the pending entry is
//!   walked to (its setter, Move queued; a dead one clears `+0x500`) or the
//!   Foot idles. Then the timer: `ftol(Rate * 900)` plus one Scenario
//!   `RandomRanged(0, 2)` (`0x004D946C..0x004D9497`).
//! - FootClass::AI's TryEnterTransport (`0x0070D7E0`) for a `+0x500` entry:
//!   HELLO; CAN_LOAD ROGER queues Enter, sets the destination and clears
//!   `+0x500`; any other answer queues NONE, sets NULL, clears `+0x500` and
//!   BREAKs.
//! - Arrival (`sim::movement::per_cell`): an infantryman's carrier's Tag
//!   hears event 1, whose triggers may act; the Infantry building arm sends
//!   DOCK_NOW (a depot queues its Repair and his Sleep, a refinery his
//!   Unload). A refusal sets NULL, queues Guard and Scatters from no
//!   coordinate: one Scenario `RandomRanged(0, 4)` once an infantryman's
//!   Scatter is admitted (`0x0051D2D9`), none for a Unit (`0x00743BE0`).
//! - [`board_passenger`]: the ArchiveTarget, OnBridge, `+0xC4` and the
//!   gattling spin cleared, a captive freed, then Limbo, which BREAKs every
//!   contact and conceals him; the arm's HELLO or house power
//!   invalidation, AddPassenger, an open-topped rider's Guard orders and
//!   logic entry, a gunner's weapon, and Stop_Moving after the building arm.
//! - Action 14 orders one member at a time; its next comes once his Limbo
//!   broke the transport's contact.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ (ObjectType), sim/game_entity, sim/entity_store.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

mod departure;
pub(crate) mod garrison_eject;
pub(crate) use departure::{DepartureFailure, release_unloading_passenger};
pub use departure::{DepartureRoute, depart_cargo_head, exit_cell_position};
#[cfg(any(test, feature = "test-support"))]
pub use departure::{depart_cargo_head_at_for_test, reveal_unloaded_passenger};

use vera20k_wasm_ext_abi::triggers::{EVENT_PASSENGER_ADDED, EVENT_TRANSPORT_ENTERED};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_garrison::ares_occupier_entered;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::refresh_garrison_anims;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::client_world;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::reveal::current_reveal_request;
use crate::sim::world::{ConcealOutcome, FrameEffects, SimSoundEvent, Simulation, UninitContext};

pub(crate) use vera20k_sim_world::sim::passenger_state::CarrierLink;
pub use vera20k_sim_world::sim::passenger_state::{
    BuildingOccupants, PassengerCargo, PassengerRole,
};

impl ObjectSubstrate {
    /// Admission follows successful Limbo or construction in Limbo. No
    /// callback runs between the building append and the rider link.
    pub(crate) fn attach_garrison_occupant(&mut self, building: u64, rider: u64) -> Option<i32> {
        if !self.entities.contains(rider) {
            return None;
        }
        self.append_garrison_member(building, rider)
    }

    fn append_garrison_member(&mut self, building: u64, rider: u64) -> Option<i32> {
        let occupants = self
            .entities
            .get_mut(building)?
            .passenger_role_mut()
            .occupants_mut();
        occupants.add(rider);
        let count = occupants.count();
        if let Some(rider) = self.entities.get_mut(rider) {
            rider
                .passenger_role_mut()
                .set_inside_transport(building, false);
        }
        Some(count)
    }

    /// Ares doTraverseTo (100130E0) transfers a source head to the target
    /// tail without a placement callback. An existing reference awaiting
    /// expiry still moves in vector order if its rider has already gone.
    pub(crate) fn transfer_garrison_head(&mut self, source: u64, target: u64) -> bool {
        if !self.entities.contains(target) {
            return false;
        }
        let Some(rider) = self
            .entities
            .get_mut(source)
            .and_then(|building| building.passenger_role_mut().occupants_mut().remove_head())
        else {
            return false;
        };
        self.append_garrison_member(target, rider);
        true
    }
}

/// TechnoClass::ClearAllInOpenTransport @ 0x007104C0: clear only each
/// Cargo member's +82 byte; do not detach +11C or pop its cargo link.
pub(crate) fn clear_all_in_open_transport(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
) {
    // Each write is the passenger's own link, never the transport's
    // cargo, so the walk reads the list in place.
    for index in 0.. {
        let Some(id) = entities
            .get(transport_id)
            .and_then(|transport| transport.passenger_role().cargo())
            .and_then(|cargo| cargo.passengers().get(index).copied())
        else {
            break;
        };
        if let Some(passenger) = entities.get_mut(id)
            && let Some(link) = passenger.passenger_role().carrier_link()
        {
            passenger
                .passenger_role_mut()
                .set_carrier_link(CarrierLink::new(link.transport_id(), false));
        }
    }
}

impl Simulation {
    /// Class AddPassenger: Techno710670 adds Cargo then plays its entry
    /// sound. Foot4DE630..4DE668 receives a Gunner only when count==1.
    /// This is not ordinary boarding admission: it writes neither Transporter
    /// nor OpenTopped, and does not clear the incoming object's orders.
    pub(crate) fn add_passenger_with_context(
        &mut self,
        carrier: u64,
        head_first: &[(u64, f64)],
        context: UninitContext<'_>,
    ) -> bool {
        self.add_passenger_voiced(carrier, head_first, true, context)
    }

    /// [`Self::add_passenger_with_context`] under VocClass::VoicesEnabled
    /// `voices`: while it is clear, VocClass::PlayGlobal (`0x00750920`)
    /// plays nothing, so the entry sound is skipped.
    fn add_passenger_voiced(
        &mut self,
        carrier: u64,
        head_first: &[(u64, f64)],
        voices: bool,
        mut context: UninitContext<'_>,
    ) -> bool {
        let Some(&(head, _)) = head_first.first() else {
            return true;
        };
        let rules_for_enter = context.rules();
        enter_transport_hook(
            &mut self.substrate.entities,
            &self.interner,
            &mut self.transport_reloaders,
            carrier,
            head,
            rules_for_enter,
        );
        // CargoClass::AddPassenger4733A0 Limbos the head first.
        let _ = self.techno_limbo_with_context(head, context.reborrow());
        if !add_cargo_members(&mut self.substrate.entities, carrier, head_first) {
            return false;
        }
        let rules = context.rules();
        if voices
            && let Some(transport) = self.substrate.entities.get(carrier)
            && let Some(sound_id) = entity_object_type(&self.interner, transport, rules)
                .and_then(|object| object.enter_transport_sound.as_deref())
        {
            let coordinate =
                crate::sim::movement::ground_pose::position_world_coord(&transport.position);
            self.sound_events.emit(SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate,
                flags: 0,
            });
            context.effects().flush_sound(|| self.client_world(), rules);
        }
        if self
            .substrate
            .entities
            .get(carrier)
            .is_some_and(|transport| {
                transport.category().is_foot()
                    && transport.passenger_role().passenger_count() == 1
                    && entity_object_type(&self.interner, transport, rules)
                        .is_some_and(|object| object.gunner)
            })
        {
            receive_gunner(
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &mut self.substrate,
                &self.houses,
                rules,
                carrier,
                head,
            );
        }
        // Wasm module `TransportEntered` and `PassengerAdded` (RFC 0001
        // appendix 4.3), after the entry completed.
        if self.trigger_runtime.module_listens(EVENT_TRANSPORT_ENTERED)
            || self.trigger_runtime.module_listens(EVENT_PASSENGER_ADDED)
        {
            for event in ModuleEvent::passengers_added(carrier, head_first) {
                self.raise_module_event(rules, context.effects(), event);
            }
        }
        true
    }

    /// Phobos `FootClass_LeaveTransport` (`Ext/Techno/Hooks.Transport.cpp:91-122`,
    /// hook `0x4DE722` after `CargoClass::RemoveFirstPassenger`): erase the
    /// passenger's reloader entries, then revert its owner when the transport
    /// resolves `SyncOwner && RevertOnExit` and an original owner exists. The
    /// latch is held across the owner change so the AutoDeath owner-change hook
    /// sees `IsOwnerChangeFromRevertOnExit`.
    pub(crate) fn leave_transport_hook(
        &mut self,
        rules: &RuleSet,
        transport_id: u64,
        passenger_id: u64,
        effects: &mut FrameEffects<'_>,
    ) {
        self.transport_reloaders.remove(passenger_id);
        if !rules.phobos() {
            return;
        }
        let Some(transport) = self.substrate.entities.get(transport_id) else {
            return;
        };
        let Some(transport_type) = self.interner.object_type(transport.type_ref(), rules) else {
            return;
        };
        let sync_owner = transport_type
            .passengers_sync_owner()
            .unwrap_or(rules.phobos_globals.passengers_sync_owner);
        let revert_on_exit = transport_type
            .passengers_sync_owner_revert_on_exit()
            .unwrap_or(rules.phobos_globals.passengers_sync_owner_revert_on_exit);
        if !(sync_owner && revert_on_exit) {
            return;
        }
        let Some(original) = self
            .substrate
            .entities
            .get(passenger_id)
            .and_then(|passenger| passenger.seldom.original_passenger_owner)
        else {
            return;
        };
        if let Some(passenger) = self.substrate.entities.get_mut(passenger_id) {
            passenger.seldom.phobos_revert_on_exit_latch.hold();
        }
        self.change_owner_with_rules(passenger_id, original, rules, None, effects);
        if let Some(passenger) = self.substrate.entities.get_mut(passenger_id) {
            passenger.seldom.phobos_revert_on_exit_latch.release();
        }
    }

    /// Ares conductAbduction's tail (10054A80), after its Limbo: the
    /// abductee's Transporter (`+0x11C`) is the abductor, an allied rider of
    /// an `OpenTopped=` abductor enters it ([`enter_open_topped`],
    /// through the DLL's thunk 10044880 at 10054FB1), then AddPassenger
    /// (vt+0x394). CreateInitialPayload's Foot arm (10043C10,
    /// `sim::ares_transports`) takes the same steps with
    /// VocClass::VoicesEnabled cleared around AddPassenger (`voices` false);
    /// it enters (10043E65) before it writes Transporter, which the guard
    /// reset does not read. Answers whether the hold took it.
    pub(crate) fn ares_abduct_into_hold(
        &mut self,
        passenger: u64,
        carrier: u64,
        size: f64,
        rider: bool,
        voices: bool,
        mut context: UninitContext<'_>,
    ) -> bool {
        if let Some(entity) = self.substrate.entities.get_mut(passenger) {
            entity
                .passenger_role_mut()
                .board_carrier(CarrierLink::new(carrier, rider));
        }
        if rider {
            enter_open_topped(&mut self.substrate.call_follow_ups, passenger);
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        self.add_passenger_voiced(carrier, &[(passenger, size)], voices, context)
    }
}

/// Transporter and SetInOpenTransport710470 belong to the arrival caller,
/// outside AddPassenger. Infantry51A45E..51A46E runs them before the class
/// call; Unit73A740..73A768 runs them afterwards. SetInOpenTransport is left
/// for the world caller.
fn mark_boarded_transport_passenger(
    substrate: &mut ObjectSubstrate,
    passenger: u64,
    carrier: u64,
    open_topped: bool,
) {
    if let Some(entity) = substrate.entities.get_mut(passenger) {
        entity
            .passenger_role_mut()
            .board_carrier(CarrierLink::new(carrier, open_topped));
    }
    if open_topped {
        enter_open_topped(&mut substrate.call_follow_ups, passenger);
    }
}

/// Phobos `TechnoClass_EnterTransport` (`Ext/Techno/Hooks.Transport.cpp:66-89`,
/// hook `0x71067B` at the head of `TechnoClass::AddPassenger`, before
/// Limbo/Cargo add): store `OriginalPassengerOwner` when the transport
/// resolves both `Passengers.SyncOwner` and `RevertOnExit`, and register an
/// eligible reloader (`ReloadInTransport=yes`, `Ammo>0`, not Aircraft or
/// Building) in `TransportReloaders` (duplicates allowed).
pub(crate) fn enter_transport_hook(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    transport_reloaders: &mut crate::sim::transport_reloaders::TransportReloaders,
    carrier: u64,
    passenger_id: u64,
    rules: &RuleSet,
) {
    let Some(transport) = entities.get(carrier) else {
        return;
    };
    let Some(transport_type) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };
    let sync_owner = transport_type
        .passengers_sync_owner()
        .unwrap_or(rules.phobos_globals.passengers_sync_owner);
    let revert_on_exit = transport_type
        .passengers_sync_owner_revert_on_exit()
        .unwrap_or(rules.phobos_globals.passengers_sync_owner_revert_on_exit);
    let store_original = rules.phobos() && sync_owner && revert_on_exit;
    let passenger_owner = entities.get(passenger_id).map(GameEntity::owner);
    let register_reloader = rules.phobos()
        && entities.get(passenger_id).is_some_and(|passenger| {
            interner
                .object_type(passenger.type_ref(), rules)
                .is_some_and(|object| {
                    passenger_is_transport_reloader(passenger.category(), object, rules)
                })
        });
    if store_original && let Some(owner) = passenger_owner {
        if let Some(passenger) = entities.get_mut(passenger_id) {
            passenger.seldom.original_passenger_owner = Some(owner);
        }
    }
    if register_reloader {
        transport_reloaders.register(passenger_id);
    }
}

/// Phobos Enter/Leave transport reloader condition (`Hooks.Transport.cpp:81-85`):
/// not Aircraft or Building, type `Ammo > 0`, resolved `ReloadInTransport`.
pub(crate) fn passenger_is_transport_reloader(
    category: crate::map::entities::EntityCategory,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    rules.phobos()
        && !matches!(
            category,
            crate::map::entities::EntityCategory::Aircraft
                | crate::map::entities::EntityCategory::Structure
        )
        && object.ammo > 0
        && object
            .reload_in_transport()
            .unwrap_or(rules.phobos_globals.reload_in_transport)
}

/// An accepted open-topped rider stays in the logic vector once its
/// SetInOpenTransport has applied.
fn debug_assert_rider_active(
    substrate: &crate::sim::world::ObjectSubstrate,
    pax_id: u64,
    open_topped: bool,
) {
    debug_assert!(
        !open_topped || (substrate.entities.contains(pax_id) && substrate.logic.contains(pax_id)),
        "accepted open-topped passenger remains active"
    );
}

/// TechnoClass::SetInOpenTransport (`0x00710470`, Ares' EnteredOpenTopped)
/// for a rider whose carrier link already marks it open-topped (`+0x82`,
/// `0x0071047D`): ResetOrdersToGuard (vt+0x3D0, `0x00710484`), then
/// LogicClass::AddObject(rider, false) (`0x00710492`), so its AI stays in
/// the logic order. Both are left for the world caller, in that order
/// ([`CallFollowUp::GuardOrders`], [`CallFollowUp::OpenToppedLogic`]).
fn enter_open_topped(call_follow_ups: &mut CallFollowUps, passenger: u64) {
    call_follow_ups.push(CallFollowUp::GuardOrders { id: passenger });
    call_follow_ups.push(CallFollowUp::OpenToppedLogic { id: passenger });
}

/// CargoClass::AddPassenger4733A0 after its Limbo of the supplied head, which
/// each world caller makes first (`techno_limbo_with_context`; none for an
/// empty chain): attach the head's existing member chain without count/size
/// admission. Answers false only when the transport is gone; an empty chain
/// changes nothing. The caller owns transport/rider policy; this native leaf
/// does not write +11C or OpenTopped. No member/Team removal or owner
/// transfer is invented here. Steam gamemd; Full65DF88 and ordinary radio
/// admission share PassengerCargo's prepend/recount owner.
pub(crate) fn add_cargo_passenger_chain(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
    head_first: &[(u64, f64)],
) -> bool {
    if head_first.is_empty() {
        return true;
    }
    let Some(transport) = entities.get_mut(transport_id) else {
        return false;
    };
    // Every native Techno has CargoClass even when Type.Passengers is0.
    // Make its empty hold at the first raw Cargo attach; ordinary
    // capacity admission remains a caller policy.
    let cargo = transport.passenger_role_mut().ensure_hold();
    // The existing size cache belongs to Cargo as well: ordinary callers
    // supply their admitted type size; retries retain the popped size.
    // Native quantity is the chain length, not its configured capacity.
    cargo.board_forced_chain(head_first);
    true
}

/// Record both the cargo chain and its inverse before boarding callbacks.
/// An Ares driver enters as cargo without setting Transporter or becoming
/// an open-topped rider. Ordinary boarding may already have set both, so
/// keep the rider state for a member already linked to this carrier.
/// Its world caller Limbos the head first, as for
/// [`add_cargo_passenger_chain`], and gets the same answer.
pub(crate) fn add_cargo_members(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
    head_first: &[(u64, f64)],
) -> bool {
    if !add_cargo_passenger_chain(entities, transport_id, head_first) {
        return false;
    }
    for &(member, _) in head_first {
        if let Some(entity) = entities.get_mut(member)
            && entity.passenger_role().inside_transport_id() != Some(transport_id)
        {
            entity
                .passenger_role_mut()
                .set_inside_transport(transport_id, false);
        }
    }
    true
}

impl Simulation {
    /// `can_enter_transport` for the client, which holds the world.
    /// Isolates playfield cell lookups so local cursor/hover/input queries
    /// never stamp the simulation's shared fallback cell.
    pub fn can_enter_transport(
        &self,
        rules: &RuleSet,
        passenger_id: u64,
        transport_id: u64,
    ) -> bool {
        let cells = self
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        can_enter_transport_in_query(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            cells.as_ref(),
            &self.ares_tunnels,
            rules,
            passenger_id,
            transport_id,
        )
    }
}

/// Whether `passenger_id` may enter `transport_id`: a `CanBeOccupied=`
/// building asks its CanBeOccupiedBy owner; any other carrier needs
/// `Passengers=` above 0, the passenger's house allied with the carrier's,
/// and the carrier's CAN_LOAD ([`crate::sim::radio::receive::can_load_query`],
/// each class receiver's answer) ROGER. The garrison click and cursor ask it
/// of a `CanBeOccupied=` building, and a spy's Capture click leaves a building
/// it may enter to the entry rows. The entry click and cursor ask the full
/// passenger rows instead ([`crate::sim::world::Simulation::entry_click_action`]).
#[allow(
    dead_code,
    reason = "internal canonical entry point alongside the isolated client wrapper"
)]
pub(crate) fn can_enter_transport(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    passenger_id: u64,
    transport_id: u64,
) -> bool {
    can_enter_transport_in_query(
        playfield_bounds,
        occupancy,
        entities,
        interner,
        type_tech_levels,
        alliances,
        houses,
        terrain,
        None,
        ares_tunnels,
        rules,
        passenger_id,
        transport_id,
    )
}

fn can_enter_transport_in_query(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    passenger_id: u64,
    transport_id: u64,
) -> bool {
    let Some((passenger, transport, passenger_obj, transport_obj, cargo)) =
        garrison_parts(entities, interner, rules, passenger_id, transport_id)
    else {
        return false;
    };
    let (Some(passenger_core), Some(transport_core)) = (
        entities.core_of(passenger_id),
        entities.core_of(transport_id),
    ) else {
        return false;
    };
    let passenger_status = passenger_core.status();
    let transport_status = transport_core.status();
    // These are order/UI lifecycle admission, not extra receiver0F gates.
    if !passenger_core.is_alive()
        || passenger_status.is_dying()
        || passenger.passenger_role().is_inside_transport()
        || !transport_core.is_alive()
        || transport_status.is_dying()
    {
        return false;
    }
    if transport_obj.can_be_occupied {
        let Some(transport_mission) = entities.mission(transport_id) else {
            return false;
        };
        return can_dock_occupier_garrison_in_query(
            passenger,
            transport,
            transport_status,
            transport_core.health(),
            transport_mission,
            passenger_obj,
            transport_obj,
            cargo,
            rules,
            playfield_bounds,
            interner,
            type_tech_levels,
            alliances,
            houses,
            terrain,
            cells,
        );
    }
    // The receiver asks its own alliance too (Building 0x0043C2D0, Unit
    // 0x00737430). A Grinder answers ROGER but carries no one.
    transport_obj.passengers > 0
        && crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            passenger.owner(),
            transport.owner(),
        )
        && crate::sim::radio::receive::can_load_query(
            occupancy,
            entities,
            interner,
            alliances,
            ares_tunnels,
            transport_id,
            passenger_id,
            rules,
        ) == crate::sim::radio::RadioResponse::Roger
}

impl Simulation {
    /// [`can_dock_occupier_garrison`] for the client, which holds the world.
    /// Isolates playfield cell lookups so local input queries never stamp the
    /// simulation's shared fallback cell.
    pub fn can_dock_occupier_garrison(
        &self,
        passenger: &GameEntity,
        building: &GameEntity,
        passenger_obj: &ObjectType,
        building_obj: &ObjectType,
        occupants: &BuildingOccupants,
        rules: &RuleSet,
    ) -> bool {
        let core = self
            .substrate
            .entities
            .core_of(building.stable_id())
            .unwrap_or_default();
        let mission = self
            .substrate
            .entities
            .mission(building.stable_id())
            .unwrap_or_default();
        let cells = self
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        can_dock_occupier_garrison_in_query(
            passenger,
            building,
            core.status(),
            core.health(),
            mission,
            passenger_obj,
            building_obj,
            occupants,
            rules,
            self.playfield_bounds(),
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            cells.as_ref(),
        )
    }
}

/// `BuildingClass::CanBeOccupiedBy @ 0x00457CE0` for an infantryman: the
/// building's type is `CanBeOccupied=`, it is not under construction or
/// being sold, it stands in the playfield and is not warped out; the
/// infantryman is an `Occupier=` of the building's house (or the building's
/// house is `MultiplayPassive=`), the building is neither full nor at red
/// health, and the infantryman is not mind-controlled. An infantryman that
/// is no `Occupier=` (`0x00457D56`) may enter only as an `Assaulter=`
/// ([`assaulter_admitted`]).
///
/// Map5785F0 tests the building's actual GetCoords through the shared
/// height-aware playfield owner, rather than the navigation rectangle.
/// Native tests the current mission `+0xAC` for Construction and Selling
/// (`0x00457D07..0x00457D19`); `building_up`/`building_down` ask the
/// effective mission, so a building whose current mission is still -1 with
/// either queued (its placement frame, a sale's queue frame) refuses one
/// frame early.
pub(crate) fn can_dock_occupier_garrison(
    passenger: &GameEntity,
    building: &GameEntity,
    building_status: crate::sim::entity_store::HotStatus,
    building_health: crate::sim::combat::Health,
    building_mission: crate::sim::mission::MissionCom,
    passenger_obj: &ObjectType,
    building_obj: &ObjectType,
    occupants: &BuildingOccupants,
    rules: &RuleSet,
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    can_dock_occupier_garrison_in_query(
        passenger,
        building,
        building_status,
        building_health,
        building_mission,
        passenger_obj,
        building_obj,
        occupants,
        rules,
        playfield_bounds,
        interner,
        type_tech_levels,
        alliances,
        houses,
        terrain,
        None,
    )
}

fn can_dock_occupier_garrison_in_query(
    passenger: &GameEntity,
    building: &GameEntity,
    building_status: crate::sim::entity_store::HotStatus,
    building_health: crate::sim::combat::Health,
    building_mission: crate::sim::mission::MissionCom,
    passenger_obj: &ObjectType,
    building_obj: &ObjectType,
    occupants: &BuildingOccupants,
    rules: &RuleSet,
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    if !building_obj.can_be_occupied {
        return false;
    }
    if building.building_up(building_mission) || building.building_down(building_mission) {
        return false;
    }
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        building,
        building_status.on_bridge(),
        terrain,
    );
    if !crate::sim::cell_rect::cell_is_in_playfield_leptons_in_query(
        (coord.x, coord.y, coord.z),
        playfield_bounds,
        terrain,
        cells,
    ) {
        return false;
    }
    // `BuildingClass::CanDock @ 0x00457D3E`: a building being warped out
    // admits nobody.
    if building_status.is_warped_out() {
        return false;
    }
    if !passenger_obj.occupier {
        return assaulter_admitted(
            passenger,
            building,
            passenger_obj,
            building_obj,
            occupants,
            interner,
            alliances,
            rules.ares_form(),
        );
    }
    let passive = owner_is_multiplay_passive(building.owner(), houses);
    let red_health = is_at_or_below_red_hp(
        building_health.current(),
        building_obj.strength,
        rules.general.condition_red,
    );
    // Ares 3.0 10017060 (hook 0x457D58) replaces the occupier arm.
    if rules.ares_form() {
        crate::sim::ares_garrison::occupier_admitted(
            type_tech_levels,
            passenger,
            building,
            passenger_obj,
            building_obj,
            occupants.count(),
            passive,
            red_health,
        )
    } else {
        let same_owner = passenger.owner() == building.owner();
        if !same_owner && !passive {
            return false;
        }
        if occupants.count() as u32 == building_obj.max_number_occupants {
            return false;
        }
        // NPATCH (NPExt bug-fix changelog item 34, issue #2966):
        // CanBeOccupiedBy @ 0x00457CE0 refuses a building at or below red
        // health (`IsRedHP @ 0x005F5CD0`, called at `0x00457D8F`) with no
        // owner exemption, so infantry released from a bunker their own house
        // let drop to red could never re-enter it. Under NPatch the
        // building's own house is exempt; every other house keeps the
        // refusal.
        if red_health && !(rules.npatch_fixes() && same_owner) {
            return false;
        }
        // `0x00457D98`: `TechnoClass::IsMindControlled`.
        !passenger.seldom.mind_control.is_mind_controlled()
    }
}

/// CanBeOccupiedBy's `Assaulter=` arm (`0x00457DAD..0x00457DD3`), for an
/// infantryman that is no `Occupier=`: an assaulter (`+0xEB5`) may enter a
/// building of a house that does not count him an ally
/// (`HouseClass::Is_Ally_ByObject @ 0x004F9A90`, asked by the building's
/// house) while it holds any occupant (vt+0x408). Red health, a full
/// building and mind control are not asked here.
///
/// Ares 3.0 `BuildingClass_CanBeOccupied_SpecificAssaulters @ 10016FD0`
/// (hook `0x00457DB7`, past the `+0xEB5` test) adds the building type's
/// `Assaulter.Level`: not negative, and at most the assaulter type's.
/// `ares` is the game's `RuleSet::ares_form`.
fn assaulter_admitted(
    passenger: &GameEntity,
    building: &GameEntity,
    passenger_obj: &ObjectType,
    building_obj: &ObjectType,
    occupants: &BuildingOccupants,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares: bool,
) -> bool {
    let assaultable = passenger_obj.assaulter
        && !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            building.owner(),
            passenger.owner(),
        )
        && occupants.count() > 0;
    let assaultable = assaultable
        && (!ares || {
            let level = building_obj.techno_combat().assaulter_level();
            level >= 0 && level <= passenger_obj.techno_combat().assaulter_level()
        });
    assaultable
}

/// [`can_dock_occupier_garrison`] by id, as `CanBeOccupiedBy`'s callers that
/// pass `this` when it is infantry and NULL otherwise (which it refuses):
/// `FootClass::EnterBattleBunker` and `InfantryClass::PerCellProcess`.
pub fn building_can_be_occupied_by(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    building_id: u64,
    infantry_id: u64,
) -> bool {
    let Some((infantry, building, infantry_obj, building_obj, cargo)) =
        garrison_parts(entities, interner, rules, infantry_id, building_id)
    else {
        return false;
    };
    if !infantry.category().is_infantry() {
        return false;
    }
    let (Some(building_core), Some(building_mission)) =
        (entities.core_of(building_id), entities.mission(building_id))
    else {
        return false;
    };
    can_dock_occupier_garrison(
        infantry,
        building,
        building_core.status(),
        building_core.health(),
        building_mission,
        infantry_obj,
        building_obj,
        cargo,
        rules,
        playfield_bounds,
        interner,
        type_tech_levels,
        alliances,
        houses,
        terrain,
    )
}

/// Read the target owner's `MultiplayPassive` house-type fact.
///
/// One source of truth: the flag is resolved from the country rules once, at
/// house creation, and stored on the house — see
/// `house_state::resolve_multiplay_passive`. An owner with no `HouseState` is
/// not passive.
fn owner_is_multiplay_passive(owner: InternedId, houses: &crate::sim::houses::Houses) -> bool {
    houses
        .get(&owner)
        .is_some_and(|house| house.multiplay_passive())
}

/// The passenger, building, their types and the independent occupants, by id:
/// what the garrison admission tests read.
fn garrison_parts<'a>(
    entities: &'a crate::sim::entity_store::EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    passenger_id: u64,
    building_id: u64,
) -> Option<(
    &'a GameEntity,
    &'a GameEntity,
    &'a ObjectType,
    &'a ObjectType,
    &'a BuildingOccupants,
)> {
    let passenger = entities.get(passenger_id)?;
    let building = entities.get(building_id)?;
    Some((
        passenger,
        building,
        interner.object_type(passenger.type_ref(), rules)?,
        interner.object_type(building.type_ref(), rules)?,
        building.passenger_role().occupants(),
    ))
}

/// The class `PerCellProcess` arm that takes a passenger aboard. Each runs
/// [`board_passenger`], which keeps their native differences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardingArm {
    /// `InfantryClass::PerCellProcess`'s building arm, after the building
    /// answered DOCK_NOW (`0x0051A2AD..0x0051A39D`).
    InfantryBuilding,
    /// Its transport arm, after the transport answered CAN_LOAD
    /// (`0x0051A3FC..0x0051A485`).
    InfantryTransport,
    /// `UnitClass::PerCellProcess`'s `UnitAbsorb=` arm, after CAN_LOAD
    /// (`0x0073A28A..0x0073A31C`).
    UnitAbsorber,
    /// Its transport arm, after CAN_LOAD (`0x0073A6E8..0x0073A793`).
    UnitTransport,
}

impl BoardingArm {
    /// The building arms add through CargoClass alone; the transport arms
    /// through `TechnoClass::AddPassenger` (vt+0x394).
    fn building(self) -> bool {
        matches!(self, Self::InfantryBuilding | Self::UnitAbsorber)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardingPreAdd {
    None,
    NoQueueEnter,
}

/// Like board_passenger, but after Limbo/OnBridge cleanup and before
/// AddPassenger it performs Phobos DoEnterNow's destination and pending-entry
/// cleanup (0x51A21B / 0x73A6D1).
pub(crate) fn board_passenger_for_no_queue_enter(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    carrier_id: u64,
    arm: BoardingArm,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    board_passenger_with_pre_add(
        sim,
        rules,
        pax_id,
        carrier_id,
        arm,
        registry,
        effects,
        BoardingPreAdd::NoQueueEnter,
    )
}

/// The admission an arm runs once its carrier said yes; its gates belong to
/// the class arrival (`sim::movement::per_cell`):
/// - every arm but the Infantry building one clears the ArchiveTarget
///   (`Set_ArchiveTarget(0)`) and OnBridge; all zero the mission tick count
///   and the gattling spin (`+0xC4`, `SetValue(0)`, `SetStage(0)`) and release
///   a captive (`CaptureManager::Free`);
/// - an `InfantryAbsorb=` building plays `EnterBioReactorSound=` at the
///   infantryman and sets `+0x439` before Limbo (`0x0051A2DF..0x0051A30F`),
///   whose house-total tail follows it (`0x0051A327..0x0051A348`);
/// - Limbo (vt+0xD4) BREAKs every contact;
/// - the Infantry building arm then HELLOs a building that does not absorb
///   infantry, or invalidates an `InfantryAbsorb=` one's house power when
///   its `ExtraPower=` is positive (`0x0051A34F..0x0051A37C`); the Unit
///   absorber arm invalidates it after the add (`0x0073A2F4..0x0073A30E`);
/// - the passenger joins the cargo, a transport's through AddPassenger,
///   which plays `EnterTransportSound=` and takes a `Gunner=` transport's
///   gunner; an `OpenTopped=` transport makes it a rider
///   (`SetInOpenTransport @ 0x00710470`);
/// - the Infantry building arm stops his movement (`0x004DF0D0`), and an
///   open-topped Unit's own riders let go of their targets
///   (`0x0073A76E..0x0073A77C`).
///
/// Every arm ends with the passenger's vt+0x11C, which repeats the
/// discovery clear its Limbo already made, so nothing follows it here.
/// Answers whether the passenger went in.
pub fn board_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    carrier_id: u64,
    arm: BoardingArm,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    board_passenger_with_pre_add(
        sim,
        rules,
        pax_id,
        carrier_id,
        arm,
        registry,
        effects,
        BoardingPreAdd::None,
    )
}

#[allow(clippy::too_many_arguments)]
fn board_passenger_with_pre_add(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    carrier_id: u64,
    arm: BoardingArm,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    pre_add: BoardingPreAdd,
) -> bool {
    let Some(pax_size) = sim.substrate.entities.get(pax_id).map(|pax| {
        sim.object_type(pax.type_ref(), rules)
            .map_or(1.0, |o| o.size)
    }) else {
        return false;
    };
    let Some(carrier) = sim
        .substrate
        .entities
        .get(carrier_id)
        .and_then(|carrier| Some((carrier.owner(), sim.object_type(carrier.type_ref(), rules)?)))
        .map(|(owner, object)| {
            (
                owner,
                object.open_topped,
                object.infantry_absorb,
                object.extra_power.output() > 0,
            )
        })
    else {
        return false;
    };
    let (carrier_owner, open_topped, infantry_absorb, extra_power) = carrier;
    // Infantry51A38A adds to every building that admitted DOCK_NOW, including
    // Hospital=yes with Passengers=0. The shared raw Cargo owner creates the
    // empty hold lazily; configured capacity remains an admission policy.
    let absorber_entry = arm == BoardingArm::InfantryBuilding && infantry_absorb;
    // `0x0051A2EF..0x0051A30A`: Foot's GetCoords (`+0x48`) before Limbo,
    // played with `VocClass::PlayAt @ 0x007509E0` once the add commits.
    let bio_reactor_entry_sound = absorber_entry
        .then(|| rules.general.enter_bio_reactor_sound.as_deref())
        .flatten()
        .and_then(|sound_id| {
            sim.substrate
                .entities
                .get_with_status(pax_id)
                .map(|(passenger, status)| {
                    (
                        sound_id,
                        crate::sim::movement::ground_pose::object_get_coords(
                            passenger,
                            status.on_bridge(),
                            sim.map.resolved_terrain.as_ref(),
                        ),
                    )
                })
        });
    if let Some((pax, pax_mission)) = sim.substrate.entities.get_mut_with_mission(pax_id) {
        // `0x0051A3FF`, `0x0073A28E`, `0x0073A6EC`.
        if arm != BoardingArm::InfantryBuilding {
            pax.set_archive_target(None);
        }
        // Infantry `0x0051A2B0..0x0051A2BE` and `0x0051A40E..0x0051A41C`,
        // Unit `0x0073A29E..0x0073A2B1` and `0x0073A6FC..0x0073A70F`.
        pax_mission.clear_ai_counter();
    }
    // Value + stage, after the (entity, mission) borrow drops.
    sim.substrate.entities.clear_gattling_stage_value(pax_id);
    // `0x0051A2DA`, `0x0051A438`, `0x0073A2CD`, `0x0073A72B`.
    if let Some(controller) = sim
        .substrate
        .entities
        .get(pax_id)
        .and_then(|pax| pax.seldom.mind_control.controller())
    {
        sim.free_unit(controller, pax_id, rules, registry, effects);
    }
    // Add_Tracking skips its house-total arm while `+0x439` is set and keeps
    // the per-type count; the post-Limbo tail removes the old `+0x2F4`
    // contribution and clears `+0x438`.
    if absorber_entry {
        sim.substrate.set_infantry_absorber_entry(pax_id, true);
    }
    let mut context = UninitContext::new(rules).with_effects(effects);
    if sim.techno_limbo_with_context(pax_id, context.reborrow()) != ConcealOutcome::Concealed {
        if absorber_entry {
            sim.substrate.set_infantry_absorber_entry(pax_id, false);
        }
        return false;
    }
    if absorber_entry {
        Simulation::account_infantry_absorber_entry(&mut sim.substrate, &mut sim.houses, pax_id);
    }
    match arm {
        BoardingArm::InfantryBuilding if !infantry_absorb => {
            crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                pax_id,
                carrier_id,
                crate::sim::radio::RadioMessage::Hello,
                crate::sim::radio::RadioPayload::default(),
                rules,
            );
        }
        BoardingArm::InfantryBuilding if extra_power => {
            Simulation::invalidate_house_power(
                &sim.houses,
                &mut sim.power_states,
                carrier_owner,
                false,
            );
        }
        _ => {}
    }
    // RESIDUAL: native clears OnBridge before Limbo (`0x0051A407`,
    // `0x0073A297`, `0x0073A6F5`), whose Pick_Up unlinks from the list
    // OnBridge names (`0x005687F0` -> RemoveContent `0x0047EA90`), so a
    // passenger boarding from a cell's bridge list stays linked there. VERA
    // clears it after Limbo, which unlinks it. Trigger: boarding with
    // OnBridge set, from a bridge deck or as a trooper Paradrop refused over
    // a bridge. Effect: native leaves the passenger in that cell's bridge
    // list. Frequency: rare. Risk: a later pass over that list meets the
    // passenger.
    if arm != BoardingArm::InfantryBuilding
        && let Some(status) = sim.substrate.entities.status_mut(pax_id)
    {
        status.on_bridge_mut().store(false);
    }
    if pre_add == BoardingPreAdd::NoQueueEnter {
        if !sim.planning_has_remaining_nodes(pax_id) {
            sim.assign_null_destination(pax_id, rules);
        }
        if let Some(passenger) = sim.substrate.entities.get_mut(pax_id) {
            passenger.clear_pending_entry();
        }
        sim.apply_call_follow_ups(rules, context.effects());
    }
    //4733A0 repeats the head's virtual Limbo before its unconditional
    //prepend.
    let prior_transporter = sim
        .substrate
        .entities
        .get(pax_id)
        .and_then(|pax| pax.passenger_role().transporter());
    if arm == BoardingArm::InfantryTransport {
        mark_boarded_transport_passenger(&mut sim.substrate, pax_id, carrier_id, open_topped);
        sim.apply_call_follow_ups(rules, context.effects());
        debug_assert_rider_active(&sim.substrate, pax_id, open_topped);
    }
    let boarded = if arm.building() {
        // A building's cargo shares VERA's carrier relation; Transporter
        // (`+0x11C`, `PassengerRole::transporter`) stays as it is.
        let _ = sim.techno_limbo_with_context(pax_id, context.reborrow());
        add_cargo_members(
            &mut sim.substrate.entities,
            carrier_id,
            &[(pax_id, pax_size)],
        )
    } else {
        sim.add_passenger_with_context(carrier_id, &[(pax_id, pax_size)], context.reborrow())
    };
    // The admitted carrier survives Limbo; Cargo creates its hold if needed.
    debug_assert!(boarded, "boarding admission changed during one transaction");
    if !boarded {
        // Recover the passenger rather than strand a concealed object if an
        // invariant is broken. Reveal does not re-run Add_Tracking, so undo
        // the entry's House+0x2F4 removal and +0x439 skip byte through the
        // owner a successful unload uses.
        if absorber_entry {
            Simulation::restore_absorbed_infantry_tracking(
                &mut sim.substrate,
                &mut sim.houses,
                pax_id,
            );
        }
        if arm == BoardingArm::InfantryTransport
            && let Some(passenger) = sim.substrate.entities.get_mut(pax_id)
        {
            let role = passenger.passenger_role_mut();
            role.clear_carrier_relation();
            role.restore_transporter(prior_transporter);
        }
        if let Some(request) = current_reveal_request(&sim.substrate.entities, pax_id) {
            let _ = sim.try_reveal_entity_with_context(pax_id, request, context);
        }
        return false;
    }
    // Boarding keeps the passenger's TarCom and passive flag: neither arm
    // nor Limbo writes them.
    if arm == BoardingArm::InfantryBuilding
        && let Some(pax) = sim.substrate.entities.get_mut(pax_id)
    {
        pax.navigation.stop_moving();
    }
    if arm.building() {
        if arm == BoardingArm::UnitAbsorber && extra_power {
            Simulation::invalidate_house_power(
                &sim.houses,
                &mut sim.power_states,
                carrier_owner,
                false,
            );
        }
    }
    if let Some((sound_id, coordinate)) = bio_reactor_entry_sound {
        sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(sound_id),
            crate::sim::anim_class::AnimWorldCoord {
                x: coordinate.x,
                y: coordinate.y,
                z: coordinate.z,
            },
        ));
    }
    if arm == BoardingArm::UnitTransport {
        mark_boarded_transport_passenger(&mut sim.substrate, pax_id, carrier_id, open_topped);
        sim.apply_call_follow_ups(rules, effects);
        debug_assert_rider_active(&sim.substrate, pax_id, open_topped);
        open_topped_passengers_take_target(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            pax_id,
            None,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    true
}

/// `InfantryClass::AddGarrisonOccupant @ 0x00522910`, the one way into a
/// garrison: `InfantryClass::PerCellProcess`'s occupier arm
/// (`sim::movement::per_cell`), shared by player and computer Capture orders. An
/// `Occupier=` infantryman leaves the map (Limbo, vt+0xD4) and is appended
/// to the building's occupants ([`BuildingOccupants::add`]); the
/// building's spatial threat is refreshed (`0x0052297F..0x0052298D`). The
/// first occupant marks the building for redraw (Mark(2), `0x0052299B`) and
/// plays `EVA_StructureGarrisoned` and `BuildingGarrisonedSound=` at the
/// infantryman (`0x005229A8..0x005229E0`, the app plays them for the
/// player's own house). A human house's occupant drops its occupy seeks
/// (`+0x690`, `+0x691`; `0x005229E5..0x005229FA`); a computer's keeps them,
/// so once ejected its Guard head seeks a bunker again. Answers whether the
/// infantryman went in.
///
/// An `Assaulter=` infantryman that is no `Occupier=` assaults instead
/// (`0x00522A09..0x00522A45`): the building's occupants are killed
/// ([`garrison_eject::kill_building_occupants`] with him as the assaulter),
/// then he drops his destination and scatters from the building's
/// coordinate ([`Simulation::turn_away_from_building`]). He never goes in.
///
/// RESIDUAL: VERA's passenger also drops its movement and order state.
pub fn add_garrison_occupant(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    building_id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Result<bool, crate::sim::world::FrameAdvanceError> {
    let Some((pax, pax_status)) = sim.substrate.entities.get_with_status(pax_id) else {
        return Ok(false);
    };
    let owner = pax.owner();
    let world = crate::sim::movement::ground_pose::object_get_coords(
        pax,
        pax_status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    )
    .into();
    let Some(object) = sim.object_type(pax.type_ref(), rules) else {
        return Ok(false);
    };
    let (occupier, assaulter) = (object.occupier, object.assaulter);
    if !sim
        .substrate
        .entities
        .get(building_id)
        .is_some_and(|building| building.category().is_structure())
    {
        return Ok(false);
    }
    let context = UninitContext::new(rules).with_effects(effects);
    if !occupier {
        if assaulter {
            garrison_eject::kill_building_occupants(sim, building_id, Some(pax_id), context);
            sim.turn_away_from_building(pax_id, building_id, rules, registry, effects)?;
        }
        return Ok(false);
    }
    if sim.techno_limbo_with_context(pax_id, context) != ConcealOutcome::Concealed {
        return Ok(false);
    }
    let Some(count) = sim.substrate.attach_garrison_occupant(building_id, pax_id) else {
        return Ok(false);
    };
    // Ares 3.0 10017240 (hook 0x52297F): an occupier of another house
    // raids the building (sim::ares_garrison).
    if rules.ares_form() {
        ares_occupier_entered(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.interner,
            &sim.type_tech_levels,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            building_id,
            owner,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.map.resolved_terrain.as_ref(),
        building_id,
        rules,
    );
    // Wasm module `TransportEntered` and `PassengerAdded` in their garrison
    // form (RFC 0001 appendix 4.3, `value2` 1).
    for event in ModuleEvent::garrison_entered(building_id, pax_id, count) {
        sim.raise_module_event(rules, effects, event);
    }
    if count == 1 {
        let type_id = sim
            .substrate
            .entities
            .get(building_id)
            .map(|building| building.type_ref());
        let _ = Simulation::mark_entity_refresh(&sim.substrate, building_id);
        if let Some(type_id) = type_id {
            sim.sound_events
                .emit(SimSoundEvent::StructureGarrisoned { owner, type_id });
        }
        sim.sound_events
            .emit(SimSoundEvent::BuildingGarrisonedSfx { owner, world });
    }
    if sim.houses.get(&owner).is_some_and(|house| house.is_human())
        && let Some(pax) = sim.substrate.entities.get_mut(pax_id)
    {
        pax.seldom.building_entry.clear_occupy_seeks();
    }
    Ok(true)
}

/// Gunner caller dispatch to UnitClass +4D4 (746420). Temporal ownership
/// moves first; its mode7 step precedes the final passenger IFVMode selector.
pub(crate) fn receive_gunner(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    transport_id: u64,
    pax_id: u64,
) {
    let Some(transport) = substrate.entities.get(transport_id) else {
        return;
    };
    let Some(object) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };
    // Aircraft/Foot bind this virtual slot to the 4DE750 stub.
    if !transport.category().is_unit() || !object.gunner {
        return;
    }
    let Some(rearm_timer) = substrate.entities.rearm_timer(pax_id) else {
        return;
    };
    // 74643A..746460 samples the donor before moving its manager. Native
    // tests nonzero, including a paused signed duration, rather than >0.
    let donor_rearming = rearm_timer.remaining(session.binary_frame() as i32) != 0;
    if substrate.temporal_receive_gunner(transport_id, pax_id) {
        if let Some(transport) = substrate.entities.get_mut(transport_id) {
            transport.set_gunner_weapon(7, object, rules.ares());
        }
        if donor_rearming {
            rearm_transferred_gunner(
                interner,
                session,
                scenario_rng,
                substrate,
                houses,
                rules,
                transport_id,
                7,
            );
        }
    }
    let mode = substrate
        .entities
        .get(pax_id)
        .and_then(|passenger| interner.object_type(passenger.type_ref(), rules))
        .map_or(0, |passenger| passenger.ifv_mode);
    if let Some(transport) = substrate.entities.get_mut(transport_id) {
        transport.set_gunner_weapon(mode, object, rules.ares());
    }
}

/// `CargoClass::RemoveFirstPassenger @ 0x00473430` on `transport_id`'s Cargo:
/// the head's id, or `None` once it carries none. A raw pop: no gunner reset,
/// sound or kill. Each caller finishes with one head before it pops the next.
pub(crate) fn pop_cargo_head(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
) -> Option<u64> {
    entities
        .get_mut(transport_id)
        .and_then(|entity| entity.passenger_role_mut().cargo_mut())
        .and_then(|cargo| cargo.unload_first())
        .map(|(id, _)| id)
}

/// Gunner caller dispatch to UnitClass +4D8 (7464E0). RemoveGunner always
/// selects mode0 after optional temporal return/LetGo, even with no gunner.
/// FootClass::RemovePassenger4DE670: the named Cargo4734B0 removal,
/// optional LeaveTransportSound and empty-hold virtual RemoveGunner.
/// The caller retains ownership of the passenger's carrier link until
/// its placement or UnInit; this operation only changes the Cargo list.
pub(crate) fn remove_cargo_passenger(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    transport_id: u64,
    passenger: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if let Some(id) = passenger
        && let Some(cargo) = substrate
            .entities
            .get_mut(transport_id)
            .and_then(|entity| entity.passenger_role_mut().cargo_mut())
    {
        cargo.disembark(id);
    }
    if passenger.is_some()
        && let Some(transport) = substrate.entities.get(transport_id)
        && let Some(sound_id) = entity_object_type(interner, transport, rules)
            .and_then(|kind| kind.leave_transport_sound.as_deref())
    {
        sounds.emit(crate::sim::world::SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound_id),
            coordinate: crate::sim::movement::ground_pose::position_world_coord(
                &transport.position,
            ),
            flags: 0,
        });
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    &*houses,
                    alliances,
                    fog,
                    terrain,
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    if substrate.entities.get(transport_id).is_some_and(|entity| {
        entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.is_empty())
            && entity_object_type(interner, entity, rules).is_some_and(|kind| kind.gunner)
    }) {
        remove_gunner(
            &mut *substrate,
            interner,
            session,
            &mut *rng,
            &mut *houses,
            &mut *power_states,
            rules,
            transport_id,
            passenger,
        );
    }
}

/// Gunner caller dispatch to UnitClass +4D8 (7464E0). RemoveGunner always
/// selects mode0 after optional temporal return/LetGo, even with no gunner.
/// `UnitClass` vtable `+0x4D8` (`0x007464E0`): the virtual RemoveGunner
/// dispatch. `FootClass::RemovePassenger @ 0x004DE670` calls it when the
/// last cargo member leaves; `InfantryClass::ReceiveDamage`'s result-4 arm
/// (`0x00518093..0x005180E2`) calls it for a dying rider whose
/// `Transporter` (`+0x11C`) is a `Gunner=` Unit. Temporal ownership moves
/// to `pax_id` first; mode0 selection always follows, even with no
/// passenger or temporal.
pub(crate) fn remove_gunner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    rules: &RuleSet,
    transport_id: u64,
    pax_id: Option<u64>,
) {
    let Some(transport) = substrate.entities.get(transport_id) else {
        return;
    };
    let Some(object) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };
    // Aircraft/Foot bind this virtual slot to the 4DE760 stub.
    if !transport.category().is_unit() || !object.gunner {
        return;
    }
    // 746502..746528 samples the IFV before transfer/LetGo. The receiving
    // passenger's current burst/rank/House are read after LetGo below.
    let donor_rearming = substrate
        .entities
        .rearm_timer(transport_id)
        .is_some_and(|timer| timer.remaining(session.binary_frame() as i32) != 0);
    if let Some(pax_id) = pax_id
        && Simulation::temporal_remove_gunner(
            &mut *substrate,
            &mut *houses,
            &mut *power_states,
            transport_id,
            pax_id,
            rules.refreshes_temporal_factories(),
        )
        && donor_rearming
    {
        rearm_transferred_gunner(
            interner,
            session,
            &mut *rng,
            &mut *substrate,
            &*houses,
            rules,
            pax_id,
            0,
        );
    }
    if let Some(transport) = substrate.entities.get_mut(transport_id) {
        transport.set_gunner_weapon(0, object, rules.ares());
    }
}

impl Simulation {
    /// [`hand_gunner_to_cargo_tail`] for the call follow-up applier
    /// ([`CallFollowUp::GunnerHandOff`]), which a Tag's spring chain nests,
    /// so its arguments stay out of that frame.
    pub(crate) fn hand_gunner_to_cargo_tail(
        &mut self,
        rules: &RuleSet,
        transport_id: u64,
        removed: Option<u64>,
    ) {
        hand_gunner_to_cargo_tail(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.houses,
            &mut self.power_states,
            rules,
            transport_id,
            removed,
        );
    }

    /// Phobos `FootClass_SetDestination_OpenToppedFireWhileMoving`
    /// (`0x4D9510`, hook 6): a moving open-topped Unit with passengers asks
    /// each passenger whether its loco/temporal target must be released
    /// because it cannot fire the selected weapon while moving.
    pub(crate) fn phobos_open_topped_set_destination_release(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !rules.phobos() {
            return;
        }
        let Some(transport) = self.substrate.entities.get(id) else {
            return;
        };
        if !transport.category().is_unit() {
            return;
        }
        let Some(transport_type) = self.interner.object_type(transport.type_ref(), rules) else {
            return;
        };
        if !transport_type.open_topped {
            return;
        }
        let passengers: Vec<u64> = transport
            .passenger_role()
            .cargo()
            .map(|cargo| cargo.passengers().to_vec())
            .unwrap_or_default();
        if passengers.is_empty() {
            return;
        }
        let transport_fire_while_moving = transport_type
            .open_topped_fire_while_moving()
            .unwrap_or(rules.phobos_globals.open_topped_fire_while_moving);
        let selected_weapon_flags = |sim: &Simulation, pax: u64, target: u64| {
            let Some((slot, entity)) = sim.substrate.entities.get_in_hot_slot(pax) else {
                return None;
            };
            let object = sim.interner.object_type(entity.type_ref(), rules)?;
            let facts = crate::sim::combat::combat_weapon::attacker_facts_with_gattling_stage(
                entity,
                sim.substrate.entities.mission_at(slot),
                object,
                sim.substrate.entities.gattling_at(slot).stage(),
            );
            let target_kind = crate::sim::combat::TargetKind::Entity(target);
            let (_, selected) = crate::sim::combat::combat_weapon::select_weapon_against(
                rules,
                entity,
                object,
                &facts,
                Some(&target_kind),
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                Some(&sim.house_alliances),
            )?;
            let selected = selected?;
            Some((
                selected.weapon.fire_while_moving,
                selected.warhead.is_locomotor,
                selected.warhead.temporal,
            ))
        };
        for pax in passengers {
            let Some(pax_entity) = self.substrate.entities.get(pax) else {
                continue;
            };
            let Some(pax_type) = self.interner.object_type(pax_entity.type_ref(), rules) else {
                continue;
            };
            let can_fire = transport_fire_while_moving
                && pax_type
                    .open_transport_fire_while_moving()
                    .unwrap_or(rules.phobos_globals.open_transport_fire_while_moving);
            let loco_target = pax_entity.lift().target();
            let temporal_target = pax_entity.temporal().link().and_then(|link| link.target());
            let release_loco = match loco_target {
                None => false,
                Some(_) if !can_fire => true,
                Some(target) => selected_weapon_flags(self, pax, target).is_some_and(
                    |(fire_while_moving, is_locomotor, _)| is_locomotor && !fire_while_moving,
                ),
            };
            let release_temporal = match temporal_target {
                None => false,
                Some(_) if !can_fire => true,
                Some(target) => selected_weapon_flags(self, pax, target)
                    .is_some_and(|(fire_while_moving, _, temporal)| temporal && !fire_while_moving),
            };
            if release_loco {
                self.release_locomotor(
                    pax,
                    true,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                );
            }
            if release_temporal {
                Simulation::temporal_let_go(
                    &mut self.substrate,
                    &mut self.houses,
                    &mut self.power_states,
                    pax,
                    rules.refreshes_temporal_factories(),
                );
            }
        }
    }
}

/// A rider's gunner hand-off once it has left `transport_id` for good
/// ([`crate::sim::world::CallFollowUp::GunnerHandOff`]): RemoveGunner
/// ([`remove_gunner`]) of `removed`, then the cargo's last passenger takes
/// the seat ([`receive_gunner`]), as Phobos' `KillSelf` limbo arm and
/// `EatPassengers` make them. Both calls keep their own Unit-only and
/// `Gunner=` guards.
pub(crate) fn hand_gunner_to_cargo_tail(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    rules: &RuleSet,
    transport_id: u64,
    removed: Option<u64>,
) {
    remove_gunner(
        substrate,
        interner,
        session,
        rng,
        houses,
        power_states,
        rules,
        transport_id,
        removed,
    );
    let last = substrate
        .entities
        .get(transport_id)
        .and_then(|entity| entity.passenger_role().cargo())
        .and_then(|cargo| cargo.passengers().last().copied());
    if let Some(last) = last {
        receive_gunner(
            interner,
            session,
            rng,
            substrate,
            houses,
            rules,
            transport_id,
            last,
        );
    }
}

/// Gunner caller dispatch to UnitClass +4D8 (7464E0). RemoveGunner always
/// selects mode0 after optional temporal return/LetGo, even with no gunner.
/// Receiving half of Unit746486..7464B8 /746561..74658F. These callbacks
/// INC the receiver's burst without FireAt's remainder, ask its actual weapon
/// slot through the shared GetROF context, then start its own timer afresh.
/// Neither copies the donor's remainder nor writes FireAt's charge delay+2F8.
/// Original body/RNG controls: `tools/spatial_oracle/ifv_turret_switching.py
/// --temporal-gunner`, consumed as `ifv_temporal_gunner.json`.
fn rearm_transferred_gunner(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    receiver: u64,
    slot: i32,
) {
    let Some(actor) = substrate.entities.get_mut(receiver) else {
        return;
    };
    let burst_index = actor.seldom.weapon_burst.advance();
    let (actor, hot) = substrate.entities.get_with_hot(receiver).unwrap();
    let body_facing = hot.body_facing();
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    let weapon = crate::sim::combat::combat_weapon::get_weapon(
        actor,
        object,
        slot,
        &substrate.entities,
        rules,
        interner,
    );
    // GetROF reads the firer's context, never its target. Keep the existing
    // snapshot adapter used by FireAt/C4; an untargeted actor uses its cell.
    let target = hot
        .attack_target()
        .target()
        .unwrap_or(crate::sim::combat::TargetKind::Cell(
            actor.position.rx(),
            actor.position.ry(),
        ));
    let snapshot = crate::sim::combat::build_attacker_snapshot(
        actor,
        body_facing,
        hot.mission(),
        target,
        None,
    );
    let live = actor.live_particles();
    let rof = crate::sim::combat::world_fire::snapshot_get_rof(
        scenario_rng,
        &*substrate,
        interner,
        houses,
        rules,
        &snapshot,
        object,
        weapon,
        live,
        burst_index,
    );
    let frame = session.binary_frame() as i32;
    if let Some(rearm_timer) = substrate.entities.rearm_timer_mut(receiver) {
        rearm_timer.start(frame, rof);
    }
}

/// `FootClass::SetLocation @ 0x004DB810`'s `OpenTopped=` tail (`0x004DB88A`
/// -> `0x007104F0`): each rider of an open-topped transport takes the
/// transport's coordinate, walked from the cargo head. Its one caller is that
/// port, [`foot_set_location`], after a changed Location.
///
/// [`foot_set_location`]: crate::sim::movement::ground_pose::foot_set_location
pub(crate) fn open_topped_riders_follow(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
) {
    let Some(transport) = entities.get(transport_id) else {
        return;
    };
    // Cargo first: every changed SetLocation asks, and the type lookup costs
    // an allocation.
    let Some(cargo) = transport
        .passenger_role()
        .cargo()
        .filter(|cargo| !cargo.passengers().is_empty())
    else {
        return;
    };
    if !interner
        .object_type(transport.type_ref(), rules)
        .is_some_and(|object| object.open_topped)
    {
        return;
    }
    let (riders, position) = (cargo.passengers().to_vec(), transport.position);
    for rider in riders {
        if let Some(entity) = entities.get_mut(rider) {
            entity.position.copy_from(position);
        }
    }
}

/// `TechnoClass::SetTargetForPassengers @ 0x00710550` behind its callers'
/// `OpenTopped=` test (`+0x5E4`): every passenger of an open-topped
/// `transport_id`, from the cargo head, takes `target` through its own
/// Assign_Target (vt+0x3C8). Callers: an order event with a target
/// (MEGAMISSION `0x004C749D`), the Stop event (`0x004C7650`, NULL),
/// DecideUnitFate (`0x0047240F`, NULL) and a unit boarding with riders of
/// its own (`0x0073A77C`, NULL). Techno Limbo's first-live OpenTopped
/// loop (`0x006F6BA0`) shares the same virtual target setter dispatch.
pub(crate) fn open_topped_passengers_take_target(
    entities: &crate::sim::entity_store::EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    transport_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    rules: &RuleSet,
) {
    let Some(transport) = entities.get(transport_id) else {
        return;
    };
    let Some(object) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };
    if !object.open_topped {
        return;
    }
    if rules.phobos()
        && target.is_some()
        && !object
            .open_topped_share_transport_target()
            .unwrap_or(rules.phobos_globals.open_topped_share_transport_target)
    {
        return;
    }
    let passengers: Vec<u64> = transport
        .passenger_role()
        .cargo()
        .map(|cargo| cargo.passengers().to_vec())
        .unwrap_or_default();
    for passenger in passengers {
        // Original71056C dispatches each receiver's virtual+3C8, including
        // Infantry51B1F0's synchronous action/path/latch effects.
        let _ = crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            passenger,
            target,
            rules,
            false,
        );
    }
}

// Object5F5CD0, reached from CanDock457D8F and ejection45821A, tests
// ratio with AH41 then separately requires signed actual HP>0.
fn is_at_or_below_red_hp(current: i32, strength: i32, condition_red: f64) -> bool {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Less, Unordered};
    current > 0
        && matches!(
            crate::sim::combat::Health::new(current).compare_ratio(strength, condition_red),
            Less | Equal | Unordered
        )
}

/// Map buildings that pass between the civilian house and their first occupant's house.
pub(crate) fn uses_civilian_garrison_ownership(
    levels: &crate::sim::world::TypeTechLevels,
    building: &GameEntity,
    object: &ObjectType,
) -> bool {
    building.category().is_structure() && object.can_be_occupied && levels.get(object) == -1
}

/// Building AI4401A3 and CheckAutoSellOrCivilian458200. Only map garrisons
/// (CanBeOccupied and TechLevel=-1) take this path. The existing house-array
/// owner resolves SideClass::FindIndex("Civilian"); no house name is special.
/// Native decision/callback evidence: tools/garrison_oracle/allegiance.py.
pub(crate) fn reconcile_civilian_garrison_owner_for_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    building_id: u64,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((building, building_core)) = sim.substrate.entities.get_with_core(building_id) else {
        return false;
    };
    let Some(object) = sim.object_type(building.type_ref(), rules) else {
        return false;
    };
    if !uses_civilian_garrison_ownership(&sim.type_tech_levels, building, object) {
        return false;
    }
    if is_at_or_below_red_hp(
        building_core.health().current(),
        object.strength,
        rules.general.condition_red,
    ) {
        garrison_eject::sell_building_occupants(
            sim,
            rules,
            building_id,
            garrison_eject::GarrisonEjectMode::Release,
            effects,
        );
    }
    //458265/4582F2 re-read the live vector after ejection.
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return false;
    };
    // Native458272 tests the vector independently of Cargo/type allocation.
    let occupants = building.passenger_role().occupants();
    let current_owner = building.owner();
    let cargo_empty = occupants.is_empty();
    //458313 reads Occupants[0], the earliest admission.
    let first_passenger = occupants.ids().first().copied();

    let Some(civilian_owner) = sim.civilian_side_house_in_pass(rules) else {
        // A malformed roster can leave the native empty arm passing NULL to
        //ChangeOwner. Preserve the real owner rather than fabricate a house.
        return false;
    };
    if !cargo_empty && current_owner == civilian_owner {
        let Some(new_owner) = first_passenger
            .and_then(|passenger_id| sim.substrate.entities.get(passenger_id))
            .map(|passenger| passenger.owner())
        else {
            return false;
        };
        refresh_garrison_anims(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building_id,
            rules,
        );
        sim.change_owner_with_rules(building_id, new_owner, rules, registry, effects);
        return new_owner != current_owner;
    }

    if cargo_empty && current_owner != civilian_owner {
        if house_is_human_player(&sim.session, &sim.houses, current_owner) {
            //4582A9: centred Voc750920, pan0x2000/volume1/no handle. The
            //configured sound plays even if the following radar event fails.
            if let Some(sound_id) = rules.general.building_abandoned_sound.as_deref() {
                sim.sound_events.emit(SimSoundEvent::VocCentered {
                    sound_id: rules.sound_name(sound_id),
                });
            }
            let building = sim.substrate.entities.get(building_id).unwrap();
            sim.sound_events.emit(SimSoundEvent::StructureAbandoned {
                owner: current_owner,
                type_id: building.type_ref(),
                radar: crate::sim::radar::RadarEventRequest::new(
                    crate::sim::radar::RadarEventType::StructureAbandoned,
                    building.position.rx(),
                    building.position.ry(),
                ),
            });
        }
        refresh_garrison_anims(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building_id,
            rules,
        );
        sim.change_owner_with_rules(building_id, civilian_owner, rules, registry, effects);
        return true;
    }

    false
}

/// Test driver for one supplied cell arrival through the class PerCell
/// owner, for every infantryman on Enter or Capture, without running the
/// separate Building AI ownership-reconciliation phase.
#[cfg(any(test, feature = "test-support"))]
fn tick_entry_arrival(sim: &mut Simulation, rules: &RuleSet) {
    use crate::sim::mission::MissionType;
    let arriving: Vec<u64> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|&id| {
            sim.substrate.entities.mission(id).is_some_and(|mission| {
                matches!(
                    mission.effective().known(),
                    Some(MissionType::Enter | MissionType::Capture)
                )
            })
        })
        .collect();
    for id in arriving {
        sim.per_cell_process(
            id,
            crate::sim::movement::PerCellReason::Arrival,
            rules,
            None,
            &mut FrameEffects::default(),
        )
        .expect("supplied infantry arrival");
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod gunner_tests;

#[cfg(all(test, tests_sim_p_s))]
mod allegiance_tests;

#[cfg(all(test, tests_sim_p_s))]
pub(crate) mod assault_tests;

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    use crate::sim::world::RevealOutcome;

    #[test]
    fn sparse_passenger_role_avoids_default_storage_and_roundtrips() {
        let mut role = crate::util::sparse::Sparse::<PassengerRole>::default();
        assert!(!role.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&role).unwrap(),
            crate::util::save_codec::serialize(&PassengerRole::default()).unwrap()
        );
        *role = PassengerRole::inside_for_test(7, true);
        assert!(role.is_stored());
        let bytes = crate::util::save_codec::serialize(&role).unwrap();
        let loaded: crate::util::sparse::Sparse<PassengerRole> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *role);
        assert_eq!(loaded.inside_transport(), Some((7, true)));
        assert_eq!(
            crate::util::save_codec::layout::describe::<crate::util::sparse::Sparse<PassengerRole>>()
                .unwrap(),
            crate::util::save_codec::layout::describe::<PassengerRole>().unwrap()
        );
    }

    /// Replays the original CargoTotalSize execution controls. Size is added
    /// to the signed accumulator in passenger-list order and FTOL's low dword
    /// is retained after each entry, so neither a Rust float sum nor a final
    /// cast is an equivalent implementation.
    #[test]
    fn cargo_total_size_matches_original_ordered_ftol_controls() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/cargo_total_size.json",
        ))
        .unwrap();

        for row in native["rows"].as_array().unwrap() {
            let head_first: Vec<(u64, f64)> = row["input"]["size_f64_bits"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(index, bits)| {
                    let bits = u64::from_str_radix(bits.as_str().unwrap(), 16)
                        .expect("native Size bits are hexadecimal u64");
                    (index as u64 + 1, f64::from_bits(bits))
                })
                .collect();
            let expected = row["total_size_i32"].as_i64().unwrap() as i32;
            let mut cargo = PassengerCargo::new(head_first.len() as u32, 0.0);
            cargo.board_forced_chain(&head_first);
            assert_eq!(
                cargo.total_size(),
                expected,
                "{}",
                row["input"]["name"].as_str().unwrap_or("unnamed control")
            );
            assert_eq!(
                expected as u32,
                u32::from_str_radix(row["eax_hex"].as_str().unwrap(), 16).unwrap(),
                "native EAX encoding for {}",
                row["input"]["name"].as_str().unwrap_or("unnamed control")
            );
        }
    }

    fn open_topped_test_rules() -> RuleSet {
        let ini = IniFile::from_str(
            "\
[InfantryTypes]
0=E1
[VehicleTypes]
0=BFRT
[AircraftTypes]
[BuildingTypes]

[E1]
Strength=125
Armor=none
Speed=4
Size=1
OpenTransportWeapon=0

[BFRT]
Strength=600
Armor=heavy
Speed=4
Passengers=5
SizeLimit=2
OpenTopped=yes

[General]
FixtureOnly=1
[AudioVisual]
ConditionRed=25%
ConditionYellow=50%
",
        );
        RuleSet::from_ini(&ini).expect("parse open-topped test rules")
    }

    fn spawn_transport(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_ref: &str,
        owner_str: &str,
        rx: u16,
        ry: u16,
    ) -> u64 {
        let stable_id = sim.substrate.allocate_stable_id();
        let owner_id = sim.interner.intern(owner_str);
        let type_id = sim.interner.intern(type_ref);
        let obj = rules.object(type_ref).expect("transport type exists");
        let mut entity = GameEntity::test_default(stable_id, type_ref, owner_str, rx, ry);
        entity.set_owner_for_test(owner_id);
        entity.set_type_ref_for_test(type_id);
        entity.set_category_for_test(EntityCategory::Unit);
        entity.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(
            obj.passengers.max(0) as u32,
            obj.size_limit,
        )));
        sim.substrate.entities.insert(entity);
        assert!(matches!(
            sim.reveal_entity_with_rules(stable_id, rules),
            RevealOutcome::Revealed { .. }
        ));
        if sim.map.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .cached_spatial_threat(stable_id)
                    .is_some(),
                "admitted fixture Unlimbo publishes Techno+508"
            );
        }
        stable_id
    }

    /// Supply an infantry arrival: Capture for a garrison, Enter for other
    /// carriers, using the same production PerCell entry owner as the walk.
    fn spawn_entering_infantry(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_ref: &str,
        owner_str: &str,
        transport_id: u64,
        rx: u16,
        ry: u16,
    ) -> u64 {
        let stable_id = sim.substrate.allocate_stable_id();
        let owner_id = sim.interner.intern(owner_str);
        let type_id = sim.interner.intern(type_ref);
        let mut ge = GameEntity::test_default(stable_id, type_ref, owner_str, rx, ry);
        ge.set_owner_for_test(owner_id);
        ge.set_type_ref_for_test(type_id);
        ge.set_category_for_test(EntityCategory::Infantry);
        ge.mission_leaf =
            crate::sim::mission::leaf::MissionLeafState::for_entity_category(ge.category());
        let capture = sim
            .substrate
            .entities
            .get(transport_id)
            .and_then(|target| sim.object_type(target.type_ref(), rules))
            .is_some_and(|object| object.can_be_occupied);
        sim.substrate.entities.insert(ge);
        assert!(matches!(
            sim.reveal_entity_with_rules(stable_id, rules),
            RevealOutcome::Revealed { .. }
        ));
        // Unlimbo commits idle before this supplied already-entering state.
        // This component fixture starts after that lifecycle, not before it.
        let (ge, mission) = sim
            .substrate
            .entities
            .get_mut_with_mission(stable_id)
            .unwrap();
        ge.navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
                transport_id,
            )));
        mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(if capture {
                crate::sim::mission::MissionType::Capture
            } else {
                crate::sim::mission::MissionType::Enter
            }),
            0,
        );
        if sim.map.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .cached_spatial_threat(stable_id)
                    .is_some(),
                "admitted fixture Unlimbo publishes Techno+508"
            );
        }
        stable_id
    }

    // --- Contract #2: lifecycle → active-order membership (conceal/reveal) ---

    #[test]
    fn open_topped_boarding_preserves_old_target_until_class_reset() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/base_defense_response.json",
        ))
        .unwrap();
        let row = native["infantry_assignment"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "target_clear")
            .unwrap();
        let rules = open_topped_test_rules();
        let mut sim = Simulation::new();
        let transport = spawn_transport(&mut sim, &rules, "BFRT", "Americans", 10, 10);
        let passenger =
            spawn_entering_infantry(&mut sim, &rules, "E1", "Americans", transport, 10, 10);
        let (actor, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(passenger)
            .unwrap();
        hot.health_mut()
            .set_for_test(row["input"]["health"].as_i64().unwrap() as i32);
        hot.attack_target_mut()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(transport)));
        actor
            .mission_leaf
            .set_foot_firing_sequence(row["before"]["firing_latch"].as_u64().unwrap() as u8);

        tick_entry_arrival(&mut sim, &rules);

        let actor = sim.substrate.entities.get(passenger).unwrap();
        assert_eq!(
            actor.passenger_role().inside_transport(),
            Some((transport, true))
        );
        assert!(sim.substrate.entities.attack_target_of(passenger).is_none());
        // Original51B20E clears68D on a changed live target before any Doing
        // admission. Limbo51DF10 has already forced Ready during boarding;
        // therefore only this independent native latch output is transported
        // from target_clear, not that row's action/Stage result. The synthetic
        // rules intentionally lack ART; no full boarding parity is claimed.
        assert_eq!(
            actor.mission_leaf.foot_firing_sequence_latch(),
            row["after"]["firing_latch"].as_u64().unwrap() as u8,
            "SetInOpenTransport710484 must observe the former TarCom",
        );
    }

    /// Retail depots and refineries have no configured passenger capacity.
    /// Their absence of ordinary transport admission does not constrain the
    /// raw Cargo leaf used by an already-admitted building entry.
    #[test]
    fn retail_no_service_building_carries_passengers() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let mut services = 0;
        for name in &rules.building_ids {
            let Some(object) = rules.object(name) else {
                continue;
            };
            if object.unit_repair || object.unit_reload || object.dock_unload {
                services += 1;
                assert!(object.passengers <= 0, "{name}");
            }
        }
        assert!(services > 0, "retail has depots and refineries");
    }

    /// Client-side garrison queries (`Simulation::can_enter_transport` and
    /// `Simulation::can_dock_occupier_garrison`) isolate playfield lookups so
    /// hovering or running smart/ferry checks on an off-map building never
    /// stamps the simulation's live fallback cell or alters `state_hash()`.
    #[test]
    fn client_garrison_queries_leave_shared_cell_dummy_untouched() {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n\
             [BuildingTypes]\n0=CAGARD\n\
             [E1]\nStrength=100\nOccupier=yes\nSpeed=4\n\
             [CAGARD]\nStrength=600\nCanBeOccupied=yes\nMaxNumberOccupants=6\n\
             [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51A7);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let gi = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let bld = sim
            .spawn_object("CAGARD", "Americans", 1, 1, 0, &rules)
            .unwrap();
        let side = 32u16;
        let allocated: Vec<_> = (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .filter(|&(x, y)| x >= 4 || y >= 4)
            .collect();
        sim.resolved_terrain_mut_for_test()
            .as_mut()
            .unwrap()
            .test_set_native_allocated_cells(&allocated);
        sim.entity_mut_for_test(gi)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(2, 0)));
        sim.effective_shared_cell_dummy().stamp_coord(2, 0);

        let dummy_before = sim.effective_shared_cell_dummy().snapshot();
        let hash_before = sim.state_hash();

        assert!(sim.can_enter_transport(&rules, gi, bld));
        let passenger = sim.entities().get(gi).unwrap();
        let building = sim.entities().get(bld).unwrap();
        let p_obj = rules.object("E1").unwrap();
        let b_obj = rules.object("CAGARD").unwrap();
        assert!(sim.can_dock_occupier_garrison(
            passenger,
            building,
            p_obj,
            b_obj,
            building.passenger_role().occupants(),
            &rules,
        ));

        assert_eq!(sim.effective_shared_cell_dummy().snapshot(), dummy_before);
        assert_eq!(sim.state_hash(), hash_before);
    }
}
