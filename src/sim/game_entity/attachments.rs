//! Reads of absent attachments share one immutable record. The first
//! meaningful write creates the actor's own copy, and a clear can borrow
//! an existing slot without materializing either layer.

use super::*;

impl Attachments {
    const EMPTY: Self = Self {
        emp: Sparse::EMPTY,
        foot_air: None,
        voxel_recoil: None,
        rare_links: Sparse::EMPTY,
        passenger_role: Sparse::EMPTY,
        pending_entry: crate::sim::docking::building_dock::PendingEntry::EMPTY,
        cloak: None,
        capture_manager: None,
        parasite: FootParasite::UNLINKED,
        invulnerability: None,
        berserk: BerserkState::CALM,
        flight_attitude: FlightAttitude::LEVEL,
        sinking: SinkingState::AFLOAT,
        fall: Sparse::EMPTY,
        lift: Sparse::EMPTY,
        gattling: Sparse::EMPTY,
        low_bridge_tube_state: None,
        temporal: Sparse::EMPTY,
        damage_fires: Sparse::EMPTY,
        rocking: None,
        kratos_aircraft_attitude: None,
    };
}

impl Default for Attachments {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl GameEntity {
    /// Whether this entity carries any out-of-line [`Attachments`] storage.
    /// When `false`, every attachment-backed state (sinking, invulnerability,
    /// parasite, berserk, cloak, passenger role, lift, temporal, gattling, EMP,
    /// fall) is guaranteed to hold its default value.
    #[inline]
    pub(crate) const fn has_attachments(&self) -> bool {
        self.attachments.is_some()
    }

    #[inline]
    pub(super) fn attachments(&self) -> &Attachments {
        static EMPTY: Attachments = Attachments::EMPTY;
        self.attachments.as_deref().unwrap_or(&EMPTY)
    }

    #[inline]
    pub(super) fn attachments_mut(&mut self) -> &mut Attachments {
        self.attachments.get_or_insert_default()
    }
}

/// The rare states kept in [`Attachments`]. A reader gets the default
/// without allocating when the object has no attachments. `*_mut` creates
/// the storage for a writer that may leave a value other than the default;
/// `*_if_stored_mut` lends it only once it exists, for a writer that leaves
/// the default unchanged (a clear, a stop or a count-down).
impl GameEntity {
    /// The parasite fields ([`parasite`](crate::sim::combat::parasite)).
    #[inline]
    pub fn parasite(&self) -> &FootParasite {
        &self.attachments().parasite
    }

    #[inline]
    pub fn parasite_mut(&mut self) -> &mut FootParasite {
        &mut self.attachments_mut().parasite
    }

    #[inline]
    pub fn parasite_if_stored_mut(&mut self) -> Option<&mut FootParasite> {
        self.attachments
            .as_deref_mut()
            .map(|fields| &mut fields.parasite)
    }

    /// The class this object owns as a parasite, if any. An object without
    /// attachments owns none, so this never allocates.
    #[inline]
    pub(in crate::sim) fn parasite_class_mut(&mut self) -> Option<&mut ParasiteState> {
        self.parasite_if_stored_mut()?.class_mut()
    }

    /// The curtain state ([`is_invulnerable`]).
    ///
    /// [`is_invulnerable`]: crate::sim::superweapon::invulnerability::is_invulnerable
    #[inline]
    pub fn invulnerability(&self) -> Option<&InvulnerabilityState> {
        self.attachments.as_deref()?.invulnerability.as_ref()
    }

    #[inline]
    pub(in crate::sim) fn invulnerability_mut(&mut self) -> Option<&mut InvulnerabilityState> {
        self.attachments.as_deref_mut()?.invulnerability.as_mut()
    }

    /// Install or remove the curtain state. Removing it from an object
    /// without attachments allocates nothing.
    pub fn set_invulnerability(&mut self, state: Option<InvulnerabilityState>) {
        if state.is_some() || self.attachments.is_some() {
            self.attachments_mut().invulnerability = state;
        }
    }

    /// The curtain slot itself, for a writer that installs a state in it.
    pub(crate) fn invulnerability_slot_mut(&mut self) -> &mut Option<InvulnerabilityState> {
        &mut self.attachments_mut().invulnerability
    }

    /// The berserk status and countdown.
    #[inline]
    pub fn berserk(&self) -> BerserkState {
        self.attachments().berserk
    }

    #[inline]
    pub fn berserk_mut(&mut self) -> &mut BerserkState {
        &mut self.attachments_mut().berserk
    }

    #[inline]
    pub(in crate::sim) fn berserk_if_stored_mut(&mut self) -> Option<&mut BerserkState> {
        self.attachments
            .as_deref_mut()
            .map(|fields| &mut fields.berserk)
    }

    /// The approach pitch.
    #[inline]
    pub(crate) fn flight_attitude(&self) -> &FlightAttitude {
        &self.attachments().flight_attitude
    }

    #[inline]
    pub(crate) fn flight_attitude_mut(&mut self) -> &mut FlightAttitude {
        &mut self.attachments_mut().flight_attitude
    }

    #[inline]
    pub(crate) fn flight_attitude_if_stored_mut(&mut self) -> Option<&mut FlightAttitude> {
        self.attachments
            .as_deref_mut()
            .map(|fields| &mut fields.flight_attitude)
    }

    /// Kratos `AircraftAttitude` pitch in radians for presentation/GetFLH.
    /// The simulation clears the stored state whenever the type, locomotor or
    /// Kratos switch stops qualifying, so readers only gate the Kratos switch.
    #[inline]
    pub fn kratos_aircraft_pitch(&self) -> f32 {
        self.kratos_aircraft_attitude()
            .map_or(0.0, |state| state.pitch_radians())
    }

    /// Kratos `AircraftAttitude` runtime, absent while it is at rest.
    #[inline]
    pub(crate) fn kratos_aircraft_attitude(
        &self,
    ) -> Option<&crate::sim::aircraft::kratos_attitude::KratosAircraftAttitude> {
        self.attachments
            .as_deref()
            .and_then(|fields| fields.kratos_aircraft_attitude.as_deref())
    }

    #[inline]
    pub(crate) fn set_kratos_aircraft_attitude(
        &mut self,
        attitude: crate::sim::aircraft::kratos_attitude::KratosAircraftAttitude,
    ) {
        let fields = self.attachments_mut();
        if let Some(slot) = fields.kratos_aircraft_attitude.as_deref_mut() {
            *slot = attitude;
        } else {
            fields.kratos_aircraft_attitude = Some(Box::new(attitude));
        }
    }

    #[inline]
    pub(crate) fn clear_kratos_aircraft_attitude(&mut self) {
        if let Some(fields) = self.attachments.as_deref_mut() {
            fields.kratos_aircraft_attitude = None;
        }
    }

    /// The sinking lifetime and its sound edge.
    #[inline]
    pub fn sinking(&self) -> SinkingState {
        self.attachments().sinking
    }

    #[inline]
    pub(in crate::sim) fn sinking_mut(&mut self) -> &mut SinkingState {
        &mut self.attachments_mut().sinking
    }

    /// The object-level fall state.
    #[inline]
    pub(super) fn fall(&self) -> &ObjectFallState {
        &self.attachments().fall
    }

    #[inline]
    pub(super) fn fall_mut(&mut self) -> &mut ObjectFallState {
        &mut self.attachments_mut().fall
    }

    /// The Magnetron lift's latches and links.
    #[inline]
    pub fn lift(&self) -> &LocomotorLift {
        &self.attachments().lift
    }

    #[inline]
    pub fn lift_mut(&mut self) -> &mut LocomotorLift {
        &mut self.attachments_mut().lift
    }

    #[inline]
    pub(in crate::sim) fn lift_if_stored_mut(&mut self) -> Option<&mut LocomotorLift> {
        self.attachments.as_deref_mut()?.lift.stored_mut()
    }

    /// The Gattling stage, value and report latch.
    #[inline]
    pub fn gattling(&self) -> &GattlingState {
        &self.attachments().gattling
    }

    #[inline]
    pub(in crate::sim) fn gattling_is_stored(&self) -> bool {
        self.attachments().gattling.is_stored()
    }

    #[inline]
    pub fn gattling_mut(&mut self) -> &mut GattlingState {
        &mut self.attachments_mut().gattling
    }

    #[inline]
    pub(in crate::sim) fn gattling_if_stored_mut(&mut self) -> Option<&mut GattlingState> {
        self.attachments.as_deref_mut()?.gattling.stored_mut()
    }

    /// Store the Gattling state, in place once it has storage. The default
    /// stores nothing, and frees any storage the state had.
    pub(in crate::sim) fn set_gattling(&mut self, state: GattlingState) {
        if self.has_attachments() || state != *GattlingState::sparse_default() {
            self.attachments_mut().gattling.set_value(state);
        }
    }

    /// The retained tunnel state, while the object is in a tunnel.
    #[inline]
    pub fn low_bridge_tube_state(&self) -> Option<&LowBridgeTubeMovementState> {
        self.attachments
            .as_deref()?
            .low_bridge_tube_state
            .as_deref()
    }

    /// Enter or leave a tunnel. Leaving one without attachments allocates
    /// nothing.
    pub fn set_low_bridge_tube_state(&mut self, state: Option<LowBridgeTubeMovementState>) {
        if state.is_some() || self.has_attachments() {
            self.attachments_mut().low_bridge_tube_state = state.map(Box::new);
        }
    }

    /// The chrono weapon's link and the erase chain aimed at this object.
    #[inline]
    pub fn temporal(&self) -> &TemporalState {
        &self.attachments().temporal
    }

    #[inline]
    pub(in crate::sim) fn temporal_is_stored(&self) -> bool {
        self.attachments().temporal.is_stored()
    }

    #[inline]
    pub(in crate::sim) fn temporal_mut(&mut self) -> &mut TemporalState {
        &mut self.attachments_mut().temporal
    }

    #[inline]
    pub(in crate::sim) fn temporal_if_stored_mut(&mut self) -> Option<&mut TemporalState> {
        self.attachments.as_deref_mut()?.temporal.stored_mut()
    }

    /// Store the temporal state. The default stores nothing, and frees any
    /// storage the state had.
    pub(in crate::sim) fn set_temporal(&mut self, state: TemporalState) {
        if self.has_attachments() || state != *TemporalState::sparse_default() {
            self.attachments_mut().temporal.set_value(state);
        }
    }

    /// The damage-fire transition cache and its animation slots.
    #[inline]
    pub(crate) fn damage_fires(&self) -> &DamageFires {
        &self.attachments().damage_fires
    }

    #[inline]
    pub(crate) fn damage_fires_is_stored(&self) -> bool {
        self.attachments().damage_fires.is_stored()
    }

    #[inline]
    pub(crate) fn damage_fires_mut(&mut self) -> &mut DamageFires {
        &mut self.attachments_mut().damage_fires
    }

    /// The body-rocking state, once a producer has created it.
    #[inline]
    pub fn rocking(&self) -> Option<&RockingState> {
        self.attachments.as_deref()?.rocking.as_deref()
    }

    /// The body-rocking state, created at its native zero on the first
    /// producer's write.
    #[inline]
    pub(crate) fn rocking_mut(&mut self) -> &mut RockingState {
        self.attachments_mut()
            .rocking
            .get_or_insert_with(Box::default)
    }

    #[inline]
    pub fn rocking_if_stored_mut(&mut self) -> Option<&mut RockingState> {
        self.attachments.as_deref_mut()?.rocking.as_deref_mut()
    }

    /// Install or remove the body-rocking state. Removing it from an object
    /// without attachments allocates nothing.
    pub fn set_rocking(&mut self, state: Option<RockingState>) {
        if state.is_some() || self.has_attachments() {
            self.attachments_mut().rocking = state.map(Box::new);
        }
    }

    /// Borrow an existing slot directly. For an actor with no attachments,
    /// allocate only if the writer actually supplied a rocking state.
    pub(crate) fn with_rocking_slot<R>(
        &mut self,
        write: impl FnOnce(&mut Option<Box<RockingState>>) -> R,
    ) -> R {
        if let Some(fields) = self.attachments.as_deref_mut() {
            return write(&mut fields.rocking);
        }
        let mut slot = None;
        let result = write(&mut slot);
        if slot.is_some() {
            self.attachments_mut().rocking = slot;
        }
        result
    }
}
