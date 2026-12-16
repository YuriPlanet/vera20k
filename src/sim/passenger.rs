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

use crate::map::entities::EntityCategory;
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

/// The cargo hold of a type that holds passengers: CargoClass `Passengers`
/// (`TechnoClass+0x114`: the count, then the list head at `+0x118`, chained
/// through each passenger's `ObjectClass+0x30`), held in a
/// [`PassengerRole`].
///
/// Tracks the true CargoClass list, independently of Building occupants.
/// Passengers are stored as a Vec of stable_ids in native CargoClass list
/// order: index 0 is the list HEAD. `CargoClass::AddPassenger @ 0x004733A0`
/// PREPENDS (`passenger->next = head; head = passenger`, `0x004733FA`..
/// `0x00473400`) and `CargoClass::RemoveFirstPassenger @ 0x00473430` pops the
/// head, so every native consumer — transport unload, paradrop, sell eject —
/// releases the LAST boarded passenger first.
///
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PassengerCargo {
    /// Stable IDs in CargoClass head order (last boarded first).
    passengers: Vec<u64>,
    /// `Size=` captured for each entry in `passengers`, at the same index.
    ///
    /// CargoClass can remove an individual expiring object without receiving
    /// its size as a separate argument. Keeping the admission-time size with
    /// the entry gives the Rust cargo list the same exact bookkeeping ability.
    #[serde(default)]
    passenger_sizes: Vec<f64>,
    /// Maximum passenger count (from Passengers= in rules.ini).
    capacity: u32,
    /// Maximum Size= of individual passenger allowed (from SizeLimit= in rules.ini).
    size_limit: f64,
    /// Native CargoTotalSize's signed low-32-bit FTOL result, recomputed in
    /// passenger-list order after every mutation.
    total_size: i32,
    /// A transport's own passenger relation is independent of its cargo.
    /// Unit73A6EC..73A77C attaches it without clearing CargoClass+114;
    /// Steam gamemd.exe, original Unit739EC0 instructions.
    /// The passenger owner alone mutates this serialized relation.
    #[serde(default)]
    carrier_relation: CarrierRelation,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum CarrierRelation {
    #[default]
    Outside,
    Inside {
        transport_id: u64,
        open_topped: bool,
    },
}

/// The hull an entity is inside. VERA keeps one relation for every way in: a
/// transport's PerCellProcess arm, a building's cargo, a garrison, and
/// reinforcement or paradrop loading. gamemd's Transporter (`+0x11C`) is a
/// separate field ([`PassengerRole::transporter`]). Only the passenger owner
/// builds one; other modules read it or restore one they read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CarrierLink {
    transport_id: u64,
    /// `TechnoClass+0x82` InOpenToppedTransport (see `Role::Inside`).
    open_topped: bool,
}

impl CarrierLink {
    pub(crate) const fn transport_id(self) -> u64 {
        self.transport_id
    }

    pub(crate) const fn open_topped(self) -> bool {
        self.open_topped
    }
}

impl PassengerCargo {
    pub fn new(capacity: u32, size_limit: f64) -> Self {
        Self {
            passengers: Vec::new(),
            passenger_sizes: Vec::new(),
            capacity,
            size_limit,
            total_size: 0,
            carrier_relation: CarrierRelation::Outside,
        }
    }

    /// Number of passengers currently inside.
    pub fn count(&self) -> u32 {
        self.passengers.len() as u32
    }

    /// The passengers' stable ids, CargoClass list head first.
    pub fn passengers(&self) -> &[u64] {
        &self.passengers
    }

    /// The `Size=` each passenger had when it boarded, by index.
    pub(crate) fn passenger_sizes(&self) -> &[f64] {
        &self.passenger_sizes
    }

    /// `Passengers=`.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The transport's native double `SizeLimit=`.
    #[cfg(test)]
    pub fn size_limit(&self) -> f64 {
        self.size_limit
    }

    /// The passengers' total `Size=`.
    pub fn total_size(&self) -> i32 {
        self.total_size
    }

    /// CargoTotalSize473460: add each current passenger Size as binary64 to
    /// the signed accumulator, then apply native FTOL's signed-64 result
    /// truncated to its low 32 bits after every passenger. The passenger
    /// identity/type and session rules are immutable, so admission-time
    /// doubles remain the current Size values for this live cargo list.
    fn cargo_total_size(passenger_sizes: &[f64]) -> i32 {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

        let mut total = 0_i32;
        for &size in passenger_sizes {
            let sum = X87::add(
                X87::load_i32(total),
                X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
            );
            total = X87::ftol_i32_low_masked(sum);
        }
        total
    }

    /// Whether a carrier admits one more passenger of binary64 `Size=` into a
    /// cargo whose signed total is `total`: UnitClass::Receive_Radio
    /// `0x00737430`, message 0x0F, compares `total + Size <= Passengers=` and
    /// `Size <= SizeLimit=` (original gamemd instructions).
    ///
    /// Both the radio and VERA's AutoLoad selection planner ask this owner. Planning
    /// boards into a cargo clone with [`Self::board_forced_chain`], preserving
    /// CargoTotalSize's head-first, per-passenger truncation order.
    pub fn size_fits_transport(total: i32, size: f64, capacity: i32, size_limit: f64) -> bool {
        Self::size_fits_capacity(total, size, capacity) && Self::size_within_limit(size, size_limit)
    }

    /// Recalculate through the same order-sensitive numeric owner used by
    /// the native CargoTotalSize consumer; subtraction cannot reproduce its
    /// per-passenger truncation for fractional or negative Sizes.
    fn recompute_total_size(&mut self) {
        self.total_size = Self::cargo_total_size(&self.passenger_sizes);
    }

    /// Re-evaluate CargoTotalSize for snapshot consistency checks.
    pub(crate) fn recomputed_total_size(&self) -> i32 {
        Self::cargo_total_size(&self.passenger_sizes)
    }

    /// Apply the native binary64 `Size <= SizeLimit` admission comparison.
    /// Zero is a real limit: it refuses a positive Size.
    pub(crate) fn size_within_limit(size: f64, limit: f64) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

        matches!(
            X87::compare(
                X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
                X87::load_f64(NativeF64Bits::from_bits(limit.to_bits())),
            ),
            MaskedX87Ordering::Less | MaskedX87Ordering::Equal
        )
    }

    /// Apply Unit Receive_Radio's `cargo total + passenger Size <= Passengers`
    /// comparison, preserving the signed integer cargo total and binary64
    /// passenger value until after the x87 comparison.
    pub(crate) fn size_fits_capacity(cargo_total: i32, size: f64, capacity: i32) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

        let occupied = X87::add(
            X87::load_i32(cargo_total),
            X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
        );
        matches!(
            X87::compare(occupied, X87::load_i32(capacity)),
            MaskedX87Ordering::Less | MaskedX87Ordering::Equal
        )
    }

    /// Install a fixture's passenger list, sizes untouched.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passengers_for_test(&mut self, passengers: Vec<u64>) {
        self.passengers = passengers;
    }

    /// Install a fixture's admission-time sizes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passenger_sizes_for_test(&mut self, sizes: Vec<f64>) {
        self.passenger_sizes = sizes;
        self.recompute_total_size();
    }

    /// Whether the transport has room for a passenger of the given size.
    pub fn can_accept(&self, passenger_size: f64) -> bool {
        self.count() < self.capacity && Self::size_within_limit(passenger_size, self.size_limit)
    }

    /// Cargo4733A0 attaches an existing Foot+30 chain ahead of the old head.
    /// Full reinforcement65DF88 supplies a whole reverse-construction chain;
    /// single radio/paradrop admissions use the same storage operation.
    /// AddPassenger tests neither count nor size: radio admission's total-size
    /// gate and paradrop's `*ParaDropNum` (not PDPLANE's `Passengers=` or
    /// `SizeLimit=`) belong to those callers.
    /// Class Limbo belongs to the world caller of [`add_cargo_passenger_chain`],
    /// before this splice. Known Foot IDs replace native raw link/AbstractFlags
    /// reads.
    pub fn board_forced_chain(&mut self, head_first: &[(u64, f64)]) {
        self.passengers
            .splice(0..0, head_first.iter().map(|&(id, _)| id));
        self.passenger_sizes
            .splice(0..0, head_first.iter().map(|&(_, size)| size));
        self.recompute_total_size();
    }

    /// Remove a specific passenger. Returns true if found and removed.
    pub fn disembark(&mut self, stable_id: u64) -> bool {
        if let Some(pos) = self.passengers.iter().position(|&id| id == stable_id) {
            self.passengers.remove(pos);
            self.passenger_sizes.remove(pos);
            self.recompute_total_size();
            true
        } else {
            false
        }
    }

    /// Remove and return the list HEAD (the most recently boarded passenger)
    /// and its recorded size — `CargoClass::RemoveFirstPassenger @ 0x00473430`.
    pub(crate) fn unload_first(&mut self) -> Option<(u64, f64)> {
        if self.passengers.is_empty() {
            None
        } else {
            let id = self.passengers.remove(0);
            let passenger_size = self.passenger_sizes.remove(0);
            self.recompute_total_size();
            Some((id, passenger_size))
        }
    }

    /// Is the cargo hold empty?
    pub fn is_empty(&self) -> bool {
        self.passengers.is_empty()
    }

    /// Clear the live CargoClass contents while preserving type configuration.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_contents(&mut self) {
        self.passengers.clear();
        self.passenger_sizes.clear();
        self.total_size = 0;
    }
}

/// BuildingClass's independent append-order Occupants vector (+684/+688/+694)
/// and signed DWORD firing cursor (+69C). BuildingCtor43B8DC..43B907 creates
/// this empty state independently of CanBeOccupied/MaxNumberOccupants/Cargo.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingOccupants {
    ids: Vec<u64>,
    fire_index: i32,
}

impl BuildingOccupants {
    /// GetOccupantCount4581F0 reads the vector's count, never CargoClass+114.
    pub fn count(&self) -> i32 {
        self.ids.len() as i32
    }
    pub fn ids(&self) -> &[u64] {
        &self.ids
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn fire_index(&self) -> i32 {
        self.fire_index
    }

    /// AddGarrisonOccupant52293B..52297C appends without a capacity test.
    fn add(&mut self, id: u64) {
        self.ids.push(id);
    }

    /// FireAt6FF065..6FF085 advances the port modulo the live count. An air
    /// shot can supply the port of the soldier who actually fired.
    pub(crate) fn advance_fire_index(&mut self, fired_from: Option<i32>) {
        let count = self.count();
        if count > 0 {
            self.fire_index = fired_from.unwrap_or(self.fire_index).wrapping_add(1) % count;
        }
    }
    /// SellBuilding457DEB and KillOccupants4585CA clear the cursor first.
    fn reset_fire_index(&mut self) {
        self.fire_index = 0;
    }
    /// Ares repairs +69C after all transfers or after the occupant hit returns.
    pub(crate) fn repair_fire_index(&mut self) {
        if self.fire_index >= self.count() {
            self.reset_fire_index();
        }
    }
    fn clear(&mut self) {
        self.ids.clear();
        self.reset_fire_index();
    }
    /// Ares 3.0 doTraverseTo (`100130E0`): `Occupants.RemoveItem(0)`, the
    /// head shifted out without changing +69C.
    fn remove_head(&mut self) -> Option<u64> {
        (!self.ids.is_empty()).then(|| self.ids.remove(0))
    }
    /// BuildingPointerExpired44EAC0..44EB02 removes the first matching
    /// vector entry by shifting, without changing +69C or the rider's link,
    /// which the damage or expiry owner clears at its own stage. Its caller
    /// owns the ScenarioInit(A8E7AC) gate; ordinary Cargo expiry is separate.
    pub(crate) fn remove_expired(&mut self, id: u64) {
        if let Some(index) = self.ids.iter().position(|&entry| entry == id) {
            self.ids.remove(index);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_for_test(&mut self, id: u64) {
        self.add(id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ids_for_test(&mut self, ids: Vec<u64>) {
        self.ids = ids;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fire_index_for_test(&mut self, index: i32) {
        self.fire_index = index;
    }
}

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
        let occupants = &mut self
            .entities
            .get_mut(building)?
            .passenger_role_mut()
            .occupants;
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
            .and_then(|building| building.passenger_role_mut().occupants.remove_head())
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
                .set_carrier_link(CarrierLink {
                    open_topped: false,
                    ..link
                });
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
            entity.passenger_role_mut().board_carrier(CarrierLink {
                transport_id: carrier,
                open_topped: rider,
            });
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
        entity.passenger_role_mut().board_carrier(CarrierLink {
            transport_id: carrier,
            open_topped,
        });
    }
    if open_topped {
        enter_open_topped(&mut substrate.call_follow_ups, passenger);
    }
}

/// An accepted open-topped rider stays in the logic vector once its
/// SetInOpenTransport has applied.
fn debug_assert_rider_active(
    entities: &crate::sim::entity_store::EntityStore,
    pax_id: u64,
    open_topped: bool,
) {
    debug_assert!(
        !open_topped
            || entities
                .get(pax_id)
                .is_some_and(|rider| rider.seldom.in_logic_vector.is_member()),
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

/// The containment owner: an entity's passenger relation, true Cargo hold,
/// and independent Building occupant vector/cursor. The Techno fields are: the CargoClass
/// `Passengers` (`TechnoClass+0x114`, [`PassengerCargo`]), the Transporter
/// (`+0x11C`) and InOpenToppedTransport (`+0x82`). VERA creates a hold for
/// configured carriers or when native raw Cargo admission first uses it,
/// and keeps a transport's own relation to the
/// hull it rides in inside that hold. This module owns all of it: other
/// modules read it through these methods and change it through its boarding,
/// unload and teardown methods.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PassengerRole {
    role: Role,
    #[serde(default)]
    occupants: BuildingOccupants,
    /// `TechnoClass+0x11C` Transporter ([`Self::transporter`]).
    #[serde(default)]
    transporter: Option<u64>,
}

impl crate::util::sparse::SparseDefault for PassengerRole {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<PassengerRole> =
            std::sync::LazyLock::new(PassengerRole::default);
        &DEFAULT
    }
}

/// The stored shape of a [`PassengerRole`]. A transport keeps its own cargo
/// while riding in another hull; other entities keep the Inside
/// representation.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Role {
    /// Entity has no passenger/transport role. Most entities are this.
    #[default]
    None,
    /// Entity owns a CargoClass hold.
    Transport { cargo: Box<PassengerCargo> },
    /// Entity is inside a transport (hidden from map, not targetable).
    Inside {
        transport_id: u64,
        /// `TechnoClass+0x82` InOpenToppedTransport. Only
        /// `SetInOpenTransport @ 0x00710470` sets it, when an `OpenTopped=`
        /// transport takes the passenger aboard (Infantry `0x0051A45E`, Unit
        /// `0x0073A75D`, and Ares' abduction and InitialPayload through the
        /// DLL's thunk at 10054FB1 and 10043E65). It clears on a successful unload
        /// (`ClearInOpenTransport`, `0x0073DB98`) and the dying transport's
        /// passenger prefix (`ClearAllInOpenTransport`, `0x00737F92`), before
        /// any passenger is removed; a failed
        /// unload re-attaches the passenger with the flag still set.
        open_topped: bool,
    },
}

impl PassengerRole {
    /// The role of a Cargo carrier (`Passengers=`), with its empty hold.
    pub fn transport(cargo: PassengerCargo) -> Self {
        Self {
            role: Role::Transport {
                cargo: Box::new(cargo),
            },
            occupants: BuildingOccupants::default(),
            transporter: None,
        }
    }

    /// The hull this entity is inside, with InOpenToppedTransport (`+0x82`),
    /// independent of its own CargoClass. This is VERA's carrier relation,
    /// wider than Transporter (`+0x11C`, [`Self::transporter`]). Callers do
    /// not inspect the storage representation.
    pub fn inside_transport(&self) -> Option<(u64, bool)> {
        self.carrier_link()
            .map(|link| (link.transport_id, link.open_topped))
    }

    /// `TechnoClass+0x11C` Transporter, which gamemd keeps apart from the
    /// carrier relation. Only the transport arms of PerCellProcess set it
    /// (Infantry `0x0051A463`, Unit `0x0073A768`); `CargoClass::AddPassenger
    /// @ 0x004733A0` (a building's cargo, Full reinforcements `0x0065DF88`,
    /// paradrop loading `0x0065E7F5`) and `AddGarrisonOccupant @ 0x00522910`
    /// leave it as it is. Only the constructor (`0x006F2B93`), PointerExpired
    /// (`0x007078D5`), a dying Unit's passenger escape (`0x007380FA`) and Unit
    /// Mission_Unload's success path (`0x0073DBD1`) clear it, so a soldier an
    /// aircraft unloads (`0x004151E0`, KickOutUnit `0x00415B10`) keeps it
    /// until that aircraft dies, through any garrison or cargo he enters (no
    /// retail `[AircraftTypes]` entry has `Passengers=`).
    pub fn transporter(&self) -> Option<u64> {
        self.transporter
    }

    /// Clear Transporter (`+0x11C`) at one of its native clear sites
    /// ([`Self::transporter`]).
    pub(crate) fn clear_transporter(&mut self) {
        self.transporter = None;
    }

    /// Install the new Techno's CargoClass capacity without replacing its
    /// independently stored building occupants or Transporter pointer.
    pub(crate) fn install_hold(&mut self, capacity: u32, size_limit: f64) {
        let cargo = self.ensure_hold();
        cargo.capacity = capacity;
        cargo.size_limit = size_limit;
    }

    /// A transport arm's arrival (Infantry `0x0051A45E..0x0051A46E`, Unit
    /// `0x0073A740..0x0073A768`) or Ares abduction (10054A80): the carrier
    /// relation with `+0x82`, and Transporter naming the same hull.
    fn board_carrier(&mut self, link: CarrierLink) {
        self.set_carrier_link(link);
        self.transporter = Some(link.transport_id);
    }

    /// The whole carrier relation, for a caller that restores it.
    pub(crate) fn carrier_link(&self) -> Option<CarrierLink> {
        let (transport_id, open_topped) = match &self.role {
            Role::Inside {
                transport_id,
                open_topped,
            } => (*transport_id, *open_topped),
            Role::Transport { cargo } => match cargo.carrier_relation {
                CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                } => (transport_id, open_topped),
                CarrierRelation::Outside => return None,
            },
            Role::None => return None,
        };
        Some(CarrierLink {
            transport_id,
            open_topped,
        })
    }

    /// Successful attachment or departure rollback. Cargo and its gunner
    /// selection remain owned by the vehicle throughout this transition.
    pub(crate) fn set_carrier_link(&mut self, link: CarrierLink) {
        let CarrierLink {
            transport_id,
            open_topped,
        } = link;
        match &mut self.role {
            Role::Transport { cargo } => {
                cargo.carrier_relation = CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                };
            }
            role => {
                *role = Role::Inside {
                    transport_id,
                    open_topped,
                }
            }
        }
    }

    /// Attach without touching Transporter: a `CargoClass::AddPassenger`
    /// caller or a garrison ([`Self::transporter`]).
    pub(crate) fn set_inside_transport(&mut self, transport_id: u64, open_topped: bool) {
        self.set_carrier_link(CarrierLink {
            transport_id,
            open_topped,
        });
    }

    /// Clear only this entity's carrier link. Its own cargo remains available
    /// for unloading, retry restoration and recursive UnInit.
    pub(crate) fn clear_carrier_relation(&mut self) {
        match &mut self.role {
            Role::Transport { cargo } => cargo.carrier_relation = CarrierRelation::Outside,
            role => *role = Role::None,
        }
    }

    /// The Building vector is independent of Cargo and the carrier relation.
    pub fn occupants(&self) -> &BuildingOccupants {
        &self.occupants
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn occupants_mut_for_test(&mut self) -> &mut BuildingOccupants {
        self.occupants_mut()
    }

    /// The vector's cursor and expiry steps; admission and transfer, which
    /// also write the rider's link, are [`ObjectSubstrate`]'s.
    pub(crate) fn occupants_mut(&mut self) -> &mut BuildingOccupants {
        &mut self.occupants
    }

    /// Install a supplied Building-vector prior across the core/client test
    /// boundary. Production admission remains add_garrison_occupant522910.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_occupants_for_test(&mut self, ids: Vec<u64>, raw_fire_index: i32) {
        self.occupants.ids = ids;
        self.occupants.fire_index = raw_fire_index;
    }

    /// Returns the cargo hold if this entity is a transport.
    pub fn cargo(&self) -> Option<&PassengerCargo> {
        match &self.role {
            Role::Transport { cargo } => Some(cargo),
            _ => Option::None,
        }
    }

    /// The passenger count (`+0x114`): the cargo's, none for a non-transport.
    pub fn passenger_count(&self) -> u32 {
        self.cargo().map_or(0, PassengerCargo::count)
    }

    /// The hold of a type without `Passengers=` that is loaded anyway, made
    /// on first use: every native Techno has its CargoClass (`+0x114`), and
    /// `HouseClass::SendParadropPlanes` fills the paradrop plane's through
    /// `CargoClass::AddPassenger` (`0x0065E7F5`). The entity's own carrier
    /// relation and Transporter (`+0x11C`, [`Self::transporter`]) are not the
    /// hold's: `CargoClass::AddPassenger` (`0x004733A0`) writes neither
    /// Transporter nor `+0x82`, so the hold keeps them.
    pub(crate) fn ensure_hold(&mut self) -> &mut PassengerCargo {
        if !self.is_transport() {
            let carrier_relation = match self.role {
                Role::Inside {
                    transport_id,
                    open_topped,
                } => CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                },
                Role::None | Role::Transport { .. } => CarrierRelation::Outside,
            };
            let mut cargo = PassengerCargo::new(0, 0.0);
            cargo.carrier_relation = carrier_relation;
            self.role = Role::Transport {
                cargo: Box::new(cargo),
            };
        }
        match &mut self.role {
            Role::Transport { cargo } => cargo,
            _ => unreachable!("the hold was made above"),
        }
    }

    /// The cargo hold, for its own boarding, unload and teardown methods.
    pub fn cargo_mut(&mut self) -> Option<&mut PassengerCargo> {
        match &mut self.role {
            Role::Transport { cargo } => Some(cargo),
            _ => Option::None,
        }
    }

    /// Returns the transport ID if this entity is inside one.
    pub fn inside_transport_id(&self) -> Option<u64> {
        self.inside_transport().map(|(id, _)| id)
    }

    /// The `OpenTopped=` transport this entity rides in, if any, from the
    /// carrier relation. This stands in for the `TechnoClass+0x82`
    /// InOpenToppedTransport gate that native readers test before their
    /// `+0x11C` read (for example GetFireError `0x006FC57D`, RecordKill
    /// `0x00702E9D`, GetFLH `0x00523259`); the `+0x11C` value itself is
    /// [`Self::transporter`], which can differ once a garrison or cargo
    /// relation is involved (vera20k#3838). Read by weapon selection, the
    /// fire coordinate, InRange, GetFireError, FireAt's damage and muzzle
    /// anim, kill credit, navigation and the Temporal warp-distance check.
    pub fn open_transport_id(&self) -> Option<u64> {
        self.inside_transport()
            .and_then(|(id, open)| open.then_some(id))
    }

    /// `TechnoClass+0x82` InOpenToppedTransport.
    pub fn in_open_transport(&self) -> bool {
        self.open_transport_id().is_some()
    }

    /// True if entity is inside a transport (hidden from map).
    pub fn is_inside_transport(&self) -> bool {
        self.inside_transport().is_some()
    }

    /// True if entity owns a CargoClass hold.
    pub fn is_transport(&self) -> bool {
        matches!(self.role, Role::Transport { .. })
    }

    /// No hold and no carrier relation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_none(&self) -> bool {
        matches!(self.role, Role::None)
    }

    /// A fixture's passenger inside `transport_id`, replacing any hold.
    #[cfg(any(test, feature = "test-support"))]
    pub fn inside_for_test(transport_id: u64, open_topped: bool) -> Self {
        Self {
            role: Role::Inside {
                transport_id,
                open_topped,
            },
            occupants: BuildingOccupants::default(),
            transporter: None,
        }
    }

    /// A fixture's passenger that a transport arm took aboard: inside
    /// `transport_id` with Transporter (`+0x11C`) set, as Infantry
    /// `0x0051A463` and Unit `0x0073A768` leave it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn boarded_for_test(transport_id: u64, open_topped: bool) -> Self {
        Self {
            transporter: Some(transport_id),
            ..Self::inside_for_test(transport_id, open_topped)
        }
    }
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
            &self.substrate.capture_managers,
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
    capture_managers: &crate::sim::capture_manager::CaptureManagerStore,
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
        capture_managers,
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
    capture_managers: &crate::sim::capture_manager::CaptureManagerStore,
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
            capture_managers,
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
pub(crate) fn building_can_be_occupied_by(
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
    if infantry.category() != EntityCategory::Infantry {
        return false;
    }
    let (Some(building_core), Some(building_mission)) = (
        entities.core_of(building_id),
        entities.mission(building_id),
    ) else {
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
        if let Some(gattling) = pax.gattling_if_stored_mut() {
            gattling.set_value(0);
            gattling.set_stage(0);
        }
    }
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
        debug_assert_rider_active(&sim.substrate.entities, pax_id, open_topped);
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
            role.transporter = prior_transporter;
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
        debug_assert_rider_active(&sim.substrate.entities, pax_id, open_topped);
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
        .is_some_and(|building| building.category() == EntityCategory::Structure)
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
        None,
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
    if transport.category() != crate::map::entities::EntityCategory::Unit || !object.gunner {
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
    if transport.category() != EntityCategory::Unit || !object.gunner {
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
        .filter(|cargo| !cargo.passengers.is_empty())
    else {
        return;
    };
    if !interner
        .object_type(transport.type_ref(), rules)
        .is_some_and(|object| object.open_topped)
    {
        return;
    }
    let (riders, position) = (cargo.passengers.clone(), transport.position);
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
    if !interner
        .object_type(transport.type_ref(), rules)
        .is_some_and(|object| object.open_topped)
    {
        return;
    }
    let passengers: Vec<u64> = transport
        .passenger_role()
        .cargo()
        .map(|cargo| cargo.passengers.clone())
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
    building.category() == EntityCategory::Structure
        && object.can_be_occupied
        && levels.get(object) == -1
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
        let gi = sim.spawn_object("E1", "Americans", 10, 10, 0, &rules).unwrap();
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
