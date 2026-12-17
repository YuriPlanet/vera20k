//! The one piggyback mechanism: a locomotor temporarily displacing another.
//!
//! `IPiggyback` (IID at `0x00819088`) owns one suspended `ILocomotion`
//! reference. BEGIN takes that complete object, END transfers the same object
//! back, and save/load serializes it as a nested COM object. The Rust seam
//! mirrors ownership, not COM refcounts.
//!
//! Six classes provide the interface, by vtable: Drive `0x007E7E8C`, Walk
//! `0x007F69D4`, Teleport `0x007F4FDC`, Ship `0x007F2D68`, Jumpjet `0x007ECD44`
//! and DropPod `0x007E8254`. Fly and Rocket have none.
//!
//! The verified bodies this module is modelled on are Drive's —
//! `Begin_Piggyback` @ `0x004AF8E0` (`E_POINTER` on null, **`E_FAIL` when its
//! own slot is already occupied**, else store and AddRef), `End_Piggyback` @
//! `0x004AF930` (`E_POINTER` on a null out-pointer, **`S_FALSE` when empty**,
//! else transfer and null the slot), `Is_Ok_To_End` @ `0x004AF970`, and
//! `Save` @ `0x004AF800`, whose one-byte presence flag precedes the
//! `OleSaveToStream` of the stashed locomotor. Teleport's twins are
//! `0x00719E90` / `0x00719EE0` / `0x00719F30`; Walk's are `0x0075C850` /
//! `0x0075C8A0` / `0x0075C8E0`, none of them labelled in Ghidra, and
//! `WalkLocomotionClass::Save` is not identified at all — which is why the
//! save-shape claim above cites Drive.
//!
//! The slot itself is one interface pointer inside the *piggybacking*
//! locomotor: Drive at IPiggyback-frame `+0x50` (LocomotorBase+0x68), Teleport
//! at `+0x30`, Walk at `+0x20`.

use std::ops::Deref;

use crate::rules::locomotor_type::LocomotorKind;

use super::super::drive_state::{DriveRuntime, ShipRuntime, TrackStateMutation};
use super::super::locomotor::LocomotorState;
use super::super::track_state::TrackFamily;

/// Walk MoveTo75ACB0 / Stop75ADA0 and Mech MoveTo5B0080 / Stop5B0120 retain destination independently of the
/// committed head. Both XYZ values belong to this complete locomotor instance.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WalkRuntime {
    head: Option<crate::sim::components::DriveCoord>,
    destination: Option<crate::sim::components::DriveCoord>,
    /// Full object+34 / interface+30, read by IsMoving75AB30. Constructor
    ///75AAD3 clears; MoveTo75AD5A sets; null MoveTo/Stop clear only with no
    ///head. FindSubCellDest's head retirement does not change this byte.
    moving: bool,
    /// Full object+36 / interface+32: Is_Really_Moving_Now (75CB20), which
    /// Infantry520F40 asks. Process sets it on a fresh head (75BC2A) and a
    /// paid one (75BD25), and clears it after a failed path search (75AFD5),
    /// on a refused head (75B6A3) and on arrival (75BF60). Stop75ADEC clears
    /// it only with no paid head; Stop_Movement_Animation (75CBC0) always.
    /// It is distinct from IsMoving(+34).
    animation_moving: bool,
    /// Walk75AC80 raises +35 while ProcessMovement and its callbacks run.
    /// Only Is_Ok_To_End reads it, and only for a Walk with a stash.
    #[serde(skip)]
    in_process: bool,
}

// The Process call's transient bit is never persisted or hashed.
impl std::hash::Hash for WalkRuntime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.head.hash(state);
        self.destination.hash(state);
        self.moving.hash(state);
        self.animation_moving.hash(state);
    }
}

impl WalkRuntime {
    /// A fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(
        head: Option<crate::sim::components::DriveCoord>,
        destination: Option<crate::sim::components::DriveCoord>,
        moving: bool,
        animation_moving: bool,
    ) -> Self {
        Self {
            head,
            destination,
            moving,
            animation_moving,
            in_process: false,
        }
    }

    /// See the field.
    pub const fn head(&self) -> Option<crate::sim::components::DriveCoord> {
        self.head
    }

    /// Walk interface+24, the committed head: Process commits a fresh head
    /// and retires a paid or refused one.
    pub fn store_head(&mut self, head: Option<crate::sim::components::DriveCoord>) {
        self.head = head;
    }

    /// See the field.
    pub const fn destination(&self) -> Option<crate::sim::components::DriveCoord> {
        self.destination
    }

    /// MoveTo (`0x0075ACB0`) and Stop (`0x0075ADA0`): a null coordinate
    /// clears the destination. IsMoving is set by a destination and survives
    /// a null one while a paid head exists (`0x0075AD77` / `0x0075ADE9`).
    pub fn assign_destination(&mut self, coord: Option<crate::sim::components::DriveCoord>) {
        self.destination = coord.filter(|c| c.x != 0 || c.y != 0 || c.z != 0);
        if self.destination.is_some() {
            self.moving = true;
        } else if self.head.is_none() {
            self.moving = false;
        }
    }

    /// Mech Move_To 0x005B00CB..0x005B0111 sets IsMoving even for a null
    /// coordinate. Stop_Moving 0x005B0120 clears it only with no paid head.
    pub fn mech_move_to(&mut self, coord: crate::sim::components::DriveCoord) {
        self.assign_destination(Some(coord));
        self.moving = true;
    }

    /// Stop (`0x0075ADA0`): a null MoveTo, and with no head also clears
    /// Is_Really_Moving_Now (`0x0075ADEC`). Answers whether it did, which
    /// admits the owner's +54C callback.
    pub fn stop(&mut self) -> bool {
        self.assign_destination(None);
        if self.head.is_none() {
            self.animation_moving = false;
            return true;
        }
        false
    }

    /// `Lock` (ILocomotion +0xB0, `0x0075CB30`) nulls the destination (+0x18)
    /// and head (+0x24) and writes nothing else.
    pub fn lock(&mut self) {
        self.destination = None;
        self.head = None;
    }

    /// See the field.
    pub const fn moving(&self) -> bool {
        self.moving
    }

    /// See the field.
    pub const fn animation_moving(&self) -> bool {
        self.animation_moving
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_head_for_test(&mut self, head: Option<crate::sim::components::DriveCoord>) {
        self.head = head;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_destination_for_test(
        &mut self,
        destination: Option<crate::sim::components::DriveCoord>,
    ) {
        self.destination = destination;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_moving_for_test(&mut self, moving: bool) {
        self.moving = moving;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_animation_moving_for_test(&mut self, animation_moving: bool) {
        self.animation_moving = animation_moving;
    }

    /// Process sets Is_Really_Moving_Now on a fresh head (`0x0075BC2A`) and a
    /// paid one (`0x0075BD25`), after a nonnull head is admitted.
    pub fn begin_motion(&mut self) {
        if self.head.is_some() {
            self.animation_moving = true;
        }
    }

    /// `Stop_Movement_Animation` (`0x0075CBC0`) clears +0x36 and keeps the
    /// IsMoving byte, destination and head; Process makes the same write
    /// after a failed path search (`0x0075AFD5`) and on a refused fresh head
    /// (`0x0075B6A3`).
    pub fn stop_movement_animation(&mut self) {
        self.animation_moving = false;
    }

    /// Kratos `StandEffect::UpdateStateTechno` (`StandEffect.cpp:525`) writes
    /// Walk's Is_Really_Moving_Now (+0x36) directly to fake a moving Stand.
    pub fn write_animation_moving(&mut self, moving: bool) {
        self.animation_moving = moving;
    }

    /// Kratos `StandEffect::UpdateStateTechno` (`StandEffect.cpp:531`) writes
    /// Mech's IsMoving (+0x34) directly to fake a moving Stand.
    pub fn write_moving(&mut self, moving: bool) {
        self.moving = moving;
    }
}

/// Class-local state that travels with the locomotor object.
///
/// Special process state is carried here rather than reconstructed from a phase
/// byte when a complete locomotor is suspended or loaded.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LocomotorRuntimePayload {
    Drive(DriveRuntime),
    Walk(WalkRuntime),
    Teleport(Box<super::super::teleport_state::TeleportRuntime>),
    Rocket(Box<super::super::rocket_movement::RocketRuntime>),
    Hover(Box<super::super::hover_state::HoverRuntime>),
    Ship(ShipRuntime),
    Fly(Box<super::super::fly_height::FlyRuntime>),
    Jumpjet(Box<super::super::jumpjet_state::JumpjetRuntime>),
    Tunnel(Box<super::super::tunnel_movement::TunnelRuntime>),
}

impl LocomotorRuntimePayload {
    pub fn for_kind(kind: LocomotorKind, binary_frame: u32) -> Self {
        match kind {
            LocomotorKind::Drive => Self::Drive(DriveRuntime::at_binary_frame(binary_frame)),
            LocomotorKind::Walk | LocomotorKind::Mech => Self::Walk(WalkRuntime::default()),
            LocomotorKind::Teleport => Self::Teleport(Box::default()),
            LocomotorKind::Rocket => Self::Rocket(Box::new(
                super::super::rocket_movement::RocketRuntime::constructed(binary_frame),
            )),
            LocomotorKind::Hover => Self::Hover(Box::default()),
            LocomotorKind::Ship => Self::Ship(ShipRuntime::at_binary_frame(binary_frame)),
            LocomotorKind::Fly => Self::Fly(Box::default()),
            LocomotorKind::Jumpjet => Self::Jumpjet(Box::default()),
            LocomotorKind::Tunnel => Self::Tunnel(Box::new(
                super::super::tunnel_movement::TunnelRuntime::constructed(binary_frame),
            )),
        }
    }
}

/// The suspended locomotor: the complete object a BEGIN displaced, boxed as
/// the one nested COM object the class `Save` persists.
///
/// It keeps its own stash, so the objects form a chain: BEGIN tests only the
/// receiving object's slot (Drive `0x004AF8F4`, Teleport `0x00719EA9`),
/// which a fresh object never fills. The Chrono Warp's Teleport suspends a
/// Chrono Miner's Drive with the miner's Teleport inside it (`0x006CCB4A`),
/// and the Unit setter's Drive then suspends that Teleport (`0x0074276F`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StashedLocomotor(Box<LocomotorState>);

impl Deref for StashedLocomotor {
    type Target = LocomotorState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl StashedLocomotor {
    /// Box the object a BEGIN displaced
    /// ([`LocomotorState::suspend_beneath`]).
    pub fn new(displaced: LocomotorState) -> Self {
        Self(Box::new(displaced))
    }

    /// The suspended object, unboxed for END to make active again
    /// ([`LocomotorState::end_piggyback`]).
    pub fn into_active(self) -> LocomotorState {
        *self.0
    }

    /// Rebind the Foot's derived type caches without resuming the suspended
    /// controller or exposing its private mutable state.
    pub fn rebind_type_caches(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
    ) {
        self.0.rebind_type_caches(object);
    }

    /// Forward typed private-storage operations without exposing the boxed
    /// object's mutable state or dispatching its suspended Process.
    pub fn apply_track_state_mutation(
        &mut self,
        family: TrackFamily,
        mutation: TrackStateMutation,
    ) -> bool {
        self.0.apply_track_state_mutation(family, mutation)
    }

    /// A suspended warp Teleport finishing its own Process step
    /// ([`LocomotorState::warp_teleport_mut`]).
    pub fn warp_teleport_mut(
        &mut self,
    ) -> Option<&mut super::super::teleport_state::TeleportRuntime> {
        self.0.warp_teleport_mut()
    }

    /// A suspended Teleport's own Stop_Moving after its relocation
    /// ([`LocomotorState::teleport_process_stop`]).
    pub fn teleport_process_stop(&mut self) {
        self.0.teleport_process_stop();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_drive_state_for_test(
        &mut self,
        retained: Option<super::super::drive_state::DriveLocomotionRuntime>,
    ) -> bool {
        self.0.install_drive_state_for_test(retained)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ship_state_for_test(
        &mut self,
        retained: Option<super::super::drive_state::ShipLocomotionRuntime>,
    ) -> bool {
        self.0.install_ship_state_for_test(retained)
    }

    /// The suspended object, for fixtures. Production writes only a suspended
    /// warp Teleport's state ([`Self::warp_teleport_mut`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn suspended_mut_for_test(&mut self) -> &mut LocomotorState {
        &mut self.0
    }
}

impl LocomotorState {
    /// WalkLocomotionClass::Is_Ok_To_End @ 0x0075C8E0 reads the movement
    /// and Process bytes, the stash and the Foot's lift latch.
    pub fn walk_can_end(&self) -> bool {
        self.piggyback().is_some()
            && matches!(self.runtime_payload(), LocomotorRuntimePayload::Walk(walk)
                if !walk.moving && !walk.in_process)
    }

    pub fn set_walk_processing(&mut self, processing: bool) {
        // END cannot remove this Walk during its Process. A new controller
        // may have been put over it, so clear the original Walk in its stash.
        let mut loco = self;
        loop {
            if let Some(walk) = loco.walk_runtime_mut()
                && (processing || walk.in_process)
            {
                walk.in_process = processing;
                return;
            }
            let Some(stashed) = loco.piggyback_mut() else {
                return;
            };
            loco = &mut stashed.0;
        }
    }
}

/// The outcome of a BEGIN, mirroring the native tri-state return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeginOutcome {
    Installed,
    RefusedNull,
    RefusedNested,
}

/// BEGIN: stash the active object, with any stash of its own, and install
/// `incoming` in its place ([`LocomotorState::suspend_beneath`]). An occupied
/// slot on `incoming` is an atomic E_FAIL-style refusal.
pub fn begin_with(
    state: &mut LocomotorState,
    incoming: Option<LocomotorState>,
) -> BeginOutcome {
    let Some(incoming) = incoming else {
        return BeginOutcome::RefusedNull;
    };
    if incoming.is_overridden() {
        return BeginOutcome::RefusedNested;
    }
    state.suspend_beneath(incoming);
    BeginOutcome::Installed
}

/// Supply an effect instance beneath a fixture's existing active class without
/// reconstructing the active class or dropping its retained state.
#[cfg(any(test, feature = "test-support"))]
pub fn suspend_effect_for_test(
    active: LocomotorState,
    mut effect: LocomotorState,
) -> LocomotorState {
    assert!(active.piggyback().is_none(), "fixture already has a stash");
    assert_eq!(
        begin_with(&mut effect, Some(active)),
        BeginOutcome::Installed
    );
    effect
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::rules::locomotor_type::SpeedType;
    use crate::sim::movement::locomotor::MovementLayer;

    fn teleporter() -> LocomotorState {
        LocomotorState::for_test_kind(LocomotorKind::Teleport)
    }

    /// BEGIN refuses a null object and, as Drive (`0x004AF8F4`) and Teleport
    /// (`0x00719EA9`) do, an incoming object whose own slot is occupied. It
    /// suspends an active object that holds a stash whole, so END peels the
    /// chain one object at a time.
    #[test]
    fn begin_chains_over_a_stash_and_end_peels_one_object() {
        let mut state = teleporter();
        assert_eq!(begin_with(&mut state, None), BeginOutcome::RefusedNull);
        let mut occupied = LocomotorState::for_test_kind(LocomotorKind::Ship);
        assert!(occupied.begin_piggyback(LocomotorKind::Drive, 0));
        let before = state.clone();
        assert_eq!(
            begin_with(&mut state, Some(occupied)),
            BeginOutcome::RefusedNested
        );
        assert_eq!(state, before);

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        let driving = state.clone();
        assert!(state.begin_piggyback(LocomotorKind::Teleport, 0));
        assert_eq!(state.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state.piggyback().as_deref(), Some(&driving));
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);

        let released = state.end_piggyback().expect("the Teleport");
        assert_eq!(released.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state, driving);
        let released = state.end_piggyback().expect("the Drive");
        assert_eq!(released.active_kind(), LocomotorKind::Drive);
        assert_eq!(state, before);
        assert!(state.end_piggyback().is_none());
    }

    /// BEGIN installs a freshly constructed object and suspends the displaced
    /// one whole; END restores that object and releases the temporary,
    /// whatever happened to the temporary meanwhile.
    #[test]
    fn begin_and_end_transfer_the_complete_object() {
        let mut state = teleporter();
        state.set_speed_type_for_test(SpeedType::Wheel);
        state.power_off();
        let before = state.clone();

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(state.active_kind(), LocomotorKind::Drive);
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
        // LocomotionClass constructor 0x0055A6C0 raises Powered; the
        // temporary shares only the type's data with the displaced object.
        assert!(state.is_powered());
        assert_eq!(state.speed_type(), SpeedType::Wheel);
        assert_eq!(state.piggyback().as_deref(), Some(&before));

        state.power_off();
        let released = state.end_piggyback().expect("suspended object");
        assert_eq!(released.active_kind(), LocomotorKind::Drive);
        assert!(!released.is_powered());
        assert_eq!(state, before);
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
    }

    /// Neither swap moves the Foot: a Teleport on a bridge deck hands the
    /// deck to its Drive, and a Drive that left the deck hands the ground
    /// back (Drive and Teleport In_Which_Layer `0x004B4820` / `0x00719E20`
    /// both answer Ground; `Bridge` is the Foot's OnBridge).
    #[test]
    fn begin_and_end_keep_the_foot_layer() {
        let mut state = teleporter();
        state.set_layer_for_test(MovementLayer::Bridge);

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(state.layer(), MovementLayer::Bridge);

        state.set_layer_for_test(MovementLayer::Ground);
        let released = state.end_piggyback().expect("suspended object");
        assert_eq!(released.layer(), MovementLayer::Ground);
        assert_eq!(state.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state.layer(), MovementLayer::Ground);
    }

    #[test]
    fn piggyback_restores_complete_typed_special_payload() {
        let mut hover = super::super::super::hover_state::HoverRuntime::default();
        hover.set_head(Some(crate::sim::components::DriveCoord::cell(4, 5, 0)));
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Hover);
        state.set_runtime_payload_for_test(LocomotorRuntimePayload::Hover(Box::new(hover.clone())));

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(
            *state.runtime_payload(),
            LocomotorRuntimePayload::for_kind(LocomotorKind::Drive, 0)
        );
        assert_eq!(
            state
                .piggyback()
                .as_deref()
                .map(|stashed| stashed.runtime_payload()),
            Some(&LocomotorRuntimePayload::Hover(Box::new(hover.clone())))
        );

        assert!(state.end_piggyback().is_some());
        assert_eq!(
            *state.runtime_payload(),
            LocomotorRuntimePayload::Hover(Box::new(hover))
        );
    }

    #[test]
    fn serde_round_trip_preserves_active_and_suspended_payloads() {
        let mut hover = super::super::super::hover_state::HoverRuntime::default();
        hover.set_head(Some(crate::sim::components::DriveCoord::cell(6, 7, 0)));
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Hover);
        state.set_runtime_payload_for_test(LocomotorRuntimePayload::Hover(Box::new(hover.clone())));
        assert!(state.begin_piggyback(LocomotorKind::Rocket, 0));

        let bytes = crate::util::save_codec::serialize(&state).expect("serialize locomotor");
        let loaded: LocomotorState =
            crate::util::save_codec::deserialize(&bytes).expect("load locomotor");

        assert_eq!(
            *loaded.runtime_payload(),
            LocomotorRuntimePayload::Rocket(Box::new(
                super::super::super::rocket_movement::RocketRuntime::constructed(0)
            ))
        );
        assert_eq!(
            loaded
                .piggyback()
                .as_deref()
                .map(|stashed| stashed.runtime_payload()),
            Some(&LocomotorRuntimePayload::Hover(Box::new(hover.clone())))
        );
    }
}
