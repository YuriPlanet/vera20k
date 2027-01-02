//! State that `passenger` owns.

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
pub enum CarrierRelation {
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
pub struct CarrierLink {
    transport_id: u64,
    /// `TechnoClass+0x82` InOpenToppedTransport (see `Role::Inside`).
    open_topped: bool,
}

impl CarrierLink {
    /// A link to `transport_id`, in its open top or not.
    pub const fn new(transport_id: u64, open_topped: bool) -> Self {
        Self {
            transport_id,
            open_topped,
        }
    }

    pub const fn transport_id(self) -> u64 {
        self.transport_id
    }

    pub const fn open_topped(self) -> bool {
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
    pub fn passenger_sizes(&self) -> &[f64] {
        &self.passenger_sizes
    }

    /// `Passengers=`.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The transport's native double `SizeLimit=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn size_limit(&self) -> f64 {
        self.size_limit
    }

    /// The passengers' total `Size=`.
    pub fn total_size(&self) -> i32 {
        self.total_size
    }

    /// CargoTotalSize473460: add each current passenger Size as binary64 to
    /// the signed accumulator, then apply native FTOL's signed-64 result
    /// truncated to its low 32 bits after every passenger. Admission-time
    /// doubles are updated when a converted passenger's type changes Size.
    pub fn cargo_total_size(passenger_sizes: &[f64]) -> i32 {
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
    pub fn recompute_total_size(&mut self) {
        self.total_size = Self::cargo_total_size(&self.passenger_sizes);
    }

    /// Replace one boarded passenger's captured `Size=` after its type is
    /// converted (`TechnoExt::ConvertToType`), then recompute the ordered sum.
    pub fn update_passenger_size(&mut self, passenger_id: u64, size: f64) {
        if let Some(index) = self.passengers.iter().position(|&id| id == passenger_id)
            && let Some(entry) = self.passenger_sizes.get_mut(index)
        {
            *entry = size;
            self.recompute_total_size();
        }
    }

    /// Re-evaluate CargoTotalSize for snapshot consistency checks.
    pub fn recomputed_total_size(&self) -> i32 {
        Self::cargo_total_size(&self.passenger_sizes)
    }

    /// Apply the native binary64 `Size <= SizeLimit` admission comparison.
    /// Zero is a real limit: it refuses a positive Size.
    pub fn size_within_limit(size: f64, limit: f64) -> bool {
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
    pub fn size_fits_capacity(cargo_total: i32, size: f64, capacity: i32) -> bool {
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
    /// Class Limbo belongs to the world caller of `add_cargo_passenger_chain`,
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
    pub fn unload_first(&mut self) -> Option<(u64, f64)> {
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
    pub fn clear_contents(&mut self) {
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
    pub fn add(&mut self, id: u64) {
        self.ids.push(id);
    }

    /// FireAt6FF065..6FF085 advances the port modulo the live count. An air
    /// shot can supply the port of the soldier who actually fired.
    pub fn advance_fire_index(&mut self, fired_from: Option<i32>) {
        let count = self.count();
        if count > 0 {
            self.fire_index = fired_from.unwrap_or(self.fire_index).wrapping_add(1) % count;
        }
    }
    /// SellBuilding457DEB and KillOccupants4585CA clear the cursor first.
    pub fn reset_fire_index(&mut self) {
        self.fire_index = 0;
    }
    /// Ares repairs +69C after all transfers or after the occupant hit returns.
    pub fn repair_fire_index(&mut self) {
        if self.fire_index >= self.count() {
            self.reset_fire_index();
        }
    }
    pub fn clear(&mut self) {
        self.ids.clear();
        self.reset_fire_index();
    }
    /// Ares 3.0 doTraverseTo (`100130E0`): `Occupants.RemoveItem(0)`, the
    /// head shifted out without changing +69C.
    pub fn remove_head(&mut self) -> Option<u64> {
        (!self.ids.is_empty()).then(|| self.ids.remove(0))
    }
    /// BuildingPointerExpired44EAC0..44EB02 removes the first matching
    /// vector entry by shifting, without changing +69C or the rider's link,
    /// which the damage or expiry owner clears at its own stage. Its caller
    /// owns the ScenarioInit(A8E7AC) gate; ordinary Cargo expiry is separate.
    pub fn remove_expired(&mut self, id: u64) {
        if let Some(index) = self.ids.iter().position(|&entry| entry == id) {
            self.ids.remove(index);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_for_test(&mut self, id: u64) {
        self.add(id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ids_for_test(&mut self, ids: Vec<u64>) {
        self.ids = ids;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fire_index_for_test(&mut self, index: i32) {
        self.fire_index = index;
    }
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
pub enum Role {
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
    /// An infantry transport's boarding restores the transporter it had
    /// (`TechnoClass+0x11C`).
    pub fn restore_transporter(&mut self, transporter: Option<u64>) {
        self.transporter = transporter;
    }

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
    pub fn clear_transporter(&mut self) {
        self.transporter = None;
    }

    /// Install the new Techno's CargoClass capacity without replacing its
    /// independently stored building occupants or Transporter pointer.
    pub fn install_hold(&mut self, capacity: u32, size_limit: f64) {
        let cargo = self.ensure_hold();
        cargo.capacity = capacity;
        cargo.size_limit = size_limit;
    }

    /// A transport arm's arrival (Infantry `0x0051A45E..0x0051A46E`, Unit
    /// `0x0073A740..0x0073A768`) or Ares abduction (10054A80): the carrier
    /// relation with `+0x82`, and Transporter naming the same hull.
    pub fn board_carrier(&mut self, link: CarrierLink) {
        self.set_carrier_link(link);
        self.transporter = Some(link.transport_id);
    }

    /// The whole carrier relation, for a caller that restores it.
    pub fn carrier_link(&self) -> Option<CarrierLink> {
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
    pub fn set_carrier_link(&mut self, link: CarrierLink) {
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
    pub fn set_inside_transport(&mut self, transport_id: u64, open_topped: bool) {
        self.set_carrier_link(CarrierLink {
            transport_id,
            open_topped,
        });
    }

    /// Clear only this entity's carrier link. Its own cargo remains available
    /// for unloading, retry restoration and recursive UnInit.
    pub fn clear_carrier_relation(&mut self) {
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
    /// also write the rider's link, are `ObjectSubstrate`'s.
    pub fn occupants_mut(&mut self) -> &mut BuildingOccupants {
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
    pub fn ensure_hold(&mut self) -> &mut PassengerCargo {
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
