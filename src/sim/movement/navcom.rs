//! FootClass-style navigation destination helpers.
//!
//! These helpers model the owner `NavCom` lifecycle (Foot+0x5A4) and the
//! locomotor Move_To and Stop_Moving calls the Foot setter makes.

use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::{GameEntity, NameNote};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::jumpjet_movement::jumpjet_stop_moving;
use crate::sim::movement::tunnel_process::tunnel_stop_moving;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::fly_stop_moving;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;

/// FootClass-style owner navigation fields, owned by this module: NavCom
/// (`Foot+0x5A4`), its auxiliary slot (`Foot+0x5A0`), SuspendedNavCom
/// (`Foot+0x5A8`), the NavQueue (`Foot+0x588`, count `+0x598`) and the
/// navigation list (`Foot+0x5AC`, count `+0x5BC`) with its loop flag
/// (`Foot+0x6B1`). Their writers are the native operations below: the
/// destination setter's publication, Stop_Moving, a locomotor's Move_To, the
/// mission override's save, the list's queue and send
/// (`super::nav_list`), and the clears of PointerExpired, the MEGAMISSION
/// and IDLE events and Remove_Member.
/// Cold/rare navigation fields kept out of line so ordinary moving/idle units
/// carry a single nullable pointer instead of inline vectors and optional slots.
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
struct NavOverflow {
    nav_com_aux: Option<NavTargetRef>,
    suspended_nav_com: Option<NavTargetRef>,
    nav_queue: Vec<NavTargetRef>,
    nav_list: Vec<NavTargetRef>,
    nav_list_loops: bool,
}

static DEFAULT_NAV_OVERFLOW: NavOverflow = NavOverflow {
    nav_com_aux: None,
    suspended_nav_com: None,
    nav_queue: Vec::new(),
    nav_list: Vec::new(),
    nav_list_loops: false,
};

impl crate::util::sparse::SparseDefault for NavOverflow {
    fn sparse_default() -> &'static Self {
        &DEFAULT_NAV_OVERFLOW
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NavigationState {
    /// Foot+55C is retained lifecycle history, not current occupancy.
    neighbor_state: crate::sim::cell_neighbors::FootNeighborState,
    /// Foot timers, retry count and blockage latch survive path retirement.
    path_runtime: crate::sim::components::FootPathRuntime,
    /// Foot-owned direction replay and reference cell (+5E0/+558), shared by
    /// every locomotor instance. Retirement must not discard the owner queue.
    /// Native chain tails reload the owner at Drive4B1DF7 / Ship6A143A.
    path_replay: crate::sim::components::FootPathQueue,
    /// `Foot+0x5A4`, NavCom.
    nav_com: Option<NavTargetRef>,
    /// Rare navigation fields (`Foot+0x5A0` NavComAux, `+0x5A8` SuspendedNavCom,
    /// `+0x588` NavQueue, `+0x5AC` NavList, `+0x6B1` NavListLoops) stored out of
    /// line behind a `Sparse` pointer while preserving exact wire compatibility.
    overflow: crate::util::sparse::Sparse<NavOverflow>,
    /// A class-setter call (vt+0x480) that Rust deferred and still owes: a
    /// mission restore's `Assign_Destination(saved, 1)` (`0x004D8F99`) made
    /// where only NavCom could be written. `crate::sim::movement::track_path::complete_pending_order`
    /// makes it at the object's next Process entry.
    pending_destination_setter: bool,
    /// FootClass+530, constructor positive-zero. FootUnlimbo4D72EA..4D72F4
    /// copies TechnoType+2F0 only after successful Techno placement, neighbor
    /// publication and the optional AirTracker tail. It outlives routes and
    /// locomotor instances; native getter4DC760 reads this retained double.
    threat_avoidance_coefficient: crate::util::native_x87::NativeF64Bits,
}

#[derive(serde::Serialize)]
#[serde(rename = "NavigationState")]
struct NavigationStateWireRef<'a> {
    neighbor_state: &'a crate::sim::cell_neighbors::FootNeighborState,
    path_runtime: &'a crate::sim::components::FootPathRuntime,
    path_replay: &'a crate::sim::components::FootPathQueue,
    nav_com_aux: Option<NavTargetRef>,
    nav_com: Option<NavTargetRef>,
    suspended_nav_com: Option<NavTargetRef>,
    nav_queue: &'a [NavTargetRef],
    nav_list: &'a [NavTargetRef],
    nav_list_loops: bool,
    pending_destination_setter: bool,
    threat_avoidance_coefficient: crate::util::native_x87::NativeF64Bits,
}

#[derive(serde::Deserialize)]
#[serde(rename = "NavigationState")]
struct NavigationStateWire {
    #[serde(default)]
    neighbor_state: crate::sim::cell_neighbors::FootNeighborState,
    #[serde(default)]
    path_runtime: crate::sim::components::FootPathRuntime,
    #[serde(default)]
    path_replay: crate::sim::components::FootPathQueue,
    #[serde(default)]
    nav_com_aux: Option<NavTargetRef>,
    #[serde(default)]
    nav_com: Option<NavTargetRef>,
    #[serde(default)]
    suspended_nav_com: Option<NavTargetRef>,
    #[serde(default)]
    nav_queue: Vec<NavTargetRef>,
    #[serde(default)]
    nav_list: Vec<NavTargetRef>,
    #[serde(default)]
    nav_list_loops: bool,
    #[serde(default)]
    pending_destination_setter: bool,
    #[serde(default = "default_threat_avoidance_coefficient")]
    threat_avoidance_coefficient: crate::util::native_x87::NativeF64Bits,
}

impl serde::Serialize for NavigationState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        NavigationStateWireRef {
            neighbor_state: &self.neighbor_state,
            path_runtime: &self.path_runtime,
            path_replay: &self.path_replay,
            nav_com_aux: self.overflow.nav_com_aux,
            nav_com: self.nav_com,
            suspended_nav_com: self.overflow.suspended_nav_com,
            nav_queue: &self.overflow.nav_queue,
            nav_list: &self.overflow.nav_list,
            nav_list_loops: self.overflow.nav_list_loops,
            pending_destination_setter: self.pending_destination_setter,
            threat_avoidance_coefficient: self.threat_avoidance_coefficient,
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for NavigationState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = NavigationStateWire::deserialize(deserializer)?;
        let overflow = crate::util::sparse::Sparse::from_value(NavOverflow {
            nav_com_aux: wire.nav_com_aux,
            suspended_nav_com: wire.suspended_nav_com,
            nav_queue: wire.nav_queue,
            nav_list: wire.nav_list,
            nav_list_loops: wire.nav_list_loops,
        });
        Ok(Self {
            neighbor_state: wire.neighbor_state,
            path_runtime: wire.path_runtime,
            path_replay: wire.path_replay,
            nav_com: wire.nav_com,
            overflow,
            pending_destination_setter: wire.pending_destination_setter,
            threat_avoidance_coefficient: wire.threat_avoidance_coefficient,
        })
    }
}

const fn default_threat_avoidance_coefficient() -> crate::util::native_x87::NativeF64Bits {
    crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO
}

impl Default for NavigationState {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl NavigationState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_neighbor_state_for_test(
        &mut self,
        value: crate::sim::cell_neighbors::FootNeighborState,
    ) {
        self.neighbor_state = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_replay_for_test(&mut self, value: crate::sim::components::FootPathQueue) {
        self.path_replay = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_runtime_for_test(&mut self, value: crate::sim::components::FootPathRuntime) {
        self.path_runtime = value;
    }

    /// Foot+55C neighbor history.
    pub fn neighbor_state(&self) -> &crate::sim::cell_neighbors::FootNeighborState {
        &self.neighbor_state
    }

    pub(crate) fn neighbor_state_mut(
        &mut self,
    ) -> &mut crate::sim::cell_neighbors::FootNeighborState {
        &mut self.neighbor_state
    }

    /// The Foot path timers, retry count and blockage latch.
    pub fn path_runtime(&self) -> &crate::sim::components::FootPathRuntime {
        &self.path_runtime
    }

    pub(crate) fn path_runtime_mut(&mut self) -> &mut crate::sim::components::FootPathRuntime {
        &mut self.path_runtime
    }

    /// The Foot-owned direction replay and reference cell (+5E0/+558).
    pub fn path_replay(&self) -> &crate::sim::components::FootPathQueue {
        &self.path_replay
    }

    pub fn path_replay_mut(&mut self) -> &mut crate::sim::components::FootPathQueue {
        &mut self.path_replay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_runtime_mut_for_test(&mut self) -> &mut crate::sim::components::FootPathRuntime {
        &mut self.path_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_replay_mut_for_test(&mut self) -> &mut crate::sim::components::FootPathQueue {
        &mut self.path_replay
    }

    /// Foot constructor-owned navigation state, including its frame anchors.
    pub(crate) fn at_frame(frame: u32) -> Self {
        Self {
            neighbor_state: Default::default(),
            path_runtime: crate::sim::components::FootPathRuntime::at_frame(frame),
            path_replay: Default::default(),
            nav_com: None,
            overflow: crate::util::sparse::Sparse::default(),
            pending_destination_setter: false,
            threat_avoidance_coefficient: default_threat_avoidance_coefficient(),
        }
    }

    /// `Foot+0x5A4`, NavCom.
    pub fn nav_com(&self) -> Option<NavTargetRef> {
        self.nav_com
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn nav_com_aux_for_test(&self) -> Option<NavTargetRef> {
        self.nav_com_aux()
    }

    /// `Foot+0x5A0`, NavCom's auxiliary slot.
    pub(crate) fn nav_com_aux(&self) -> Option<NavTargetRef> {
        self.overflow.nav_com_aux
    }

    /// `Foot+0x5A8`, SuspendedNavCom.
    pub fn suspended_nav_com(&self) -> Option<NavTargetRef> {
        self.overflow.suspended_nav_com
    }

    /// `FootClass::Set_Destination`'s publication: NavComAux cleared
    /// (`0x004D94C7`), NavCom stored (`0x004D9510`, `0x004D96BC`), and an owed
    /// class-setter call ([`Self::pending_destination_setter`]) settled by the
    /// setter it stood for.
    pub(crate) fn publish_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = nav_com;
        self.pending_destination_setter = false;
    }

    /// `FootClass::Stop_Moving @ 0x004DF0D0`: NavComAux (`0x004DF0D2`) and
    /// NavCom (`0x004DF0D8`) cleared.
    pub(crate) fn stop_moving(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = None;
    }

    /// `FootClass::PointerExpired`'s NavCom arm: NavComAux (`0x004D9ABD`) and
    /// NavCom (`0x004D9AC3`) cleared when NavCom is the expiring object.
    pub(crate) fn expire_nav_com(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = None;
    }

    /// The destination prologue's NavComAux clear (vt+0x47C, `0x004D94A4`),
    /// made before its refusal tests.
    pub(crate) fn clear_nav_com_aux(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
    }

    /// FootClass::Set_NavComAux 0x004D94A0 stores the pointer at +0x5A0.
    /// EventClass::Execute calls it after Set_Destination (0x004C74BA).
    pub(crate) fn set_nav_com_aux(&mut self, target: Option<NavTargetRef>) {
        if target.is_some() || self.overflow.is_stored() {
            self.overflow.nav_com_aux = target;
        }
    }

    /// NavCom stored alone, without the setter's NavComAux clear: the null
    /// setter's re-clear after the locomotor Stop (`0x004D96BC`), a
    /// locomotor's Move_To (Jumpjet's reached cell `0x0054B44B`, Teleport's
    /// NULL when it refuses `0x00718213`) and UnitClass::PerCellProcess's dock
    /// restore (`0x0073A4E9`).
    pub(crate) fn store_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        self.nav_com = nav_com;
    }

    /// `FootClass::Override_Mission`'s save of NavCom into SuspendedNavCom
    /// (`0x004D8F5B`).
    pub(crate) fn suspend_nav_com(&mut self) {
        if self.nav_com.is_some() || self.overflow.is_stored() {
            self.overflow.suspended_nav_com = self.nav_com;
        }
    }

    /// SuspendedNavCom cleared: the MEGAMISSION event (`0x004C73C7`),
    /// `TeamClass::Remove_Member` (`0x006EA9AD`) and PointerExpired
    /// (`0x004D9A09`).
    pub(crate) fn clear_suspended_nav_com(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.suspended_nav_com = None;
        }
    }

    /// A fixture's NavCom.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_com_for_test(&mut self, nav_com: Option<NavTargetRef>) {
        self.store_nav_com(nav_com, NameNote::fixture());
    }

    /// A fixture's NavComAux.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_com_aux_for_test(&mut self, nav_com_aux: Option<NavTargetRef>) {
        if nav_com_aux.is_some() || self.overflow.is_stored() {
            self.overflow.nav_com_aux = nav_com_aux;
        }
    }

    /// A fixture's SuspendedNavCom.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_suspended_nav_com_for_test(&mut self, suspended_nav_com: Option<NavTargetRef>) {
        NameNote::fixture();
        if suspended_nav_com.is_some() || self.overflow.is_stored() {
            self.overflow.suspended_nav_com = suspended_nav_com;
        }
    }

    /// `Foot+0x588`, the NavQueue, oldest first.
    pub fn nav_queue(&self) -> &[NavTargetRef] {
        &self.overflow.nav_queue
    }

    /// A fixture's NavQueue.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_queue_for_test(&mut self, nav_queue: Vec<NavTargetRef>) {
        NameNote::fixture();
        if !nav_queue.is_empty() || self.overflow.is_stored() {
            self.overflow.nav_queue = nav_queue;
        }
    }

    /// Empty the NavQueue.
    pub(crate) fn clear_nav_queue(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_queue.clear();
        }
    }

    /// Insert at the NavQueue's front (`DynamicVectorClass` growth then a
    /// `memmove` up and a store at index 0, `0x0074231E..0x00742374`).
    pub(crate) fn push_nav_queue_front(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_queue.insert(0, target);
    }

    /// Take the NavQueue's oldest entry.
    pub(crate) fn pop_nav_queue_front(&mut self) -> Option<NavTargetRef> {
        (self.overflow.is_stored() && !self.overflow.nav_queue.is_empty())
            .then(|| self.overflow.nav_queue.remove(0))
    }

    /// Unit7447B0 appends route posts, then returns the first through the
    /// same queue owner. Entries retain their native order and duplicates.
    pub(crate) fn append_nav_queue(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_queue.push(target);
    }

    /// Append to a fixture's NavQueue.
    #[cfg(any(test, feature = "test-support"))]
    pub fn push_nav_queue_for_test(&mut self, target: NavTargetRef) {
        self.append_nav_queue(target, NameNote::fixture());
    }

    /// Keep only the NavQueue entries `keep` accepts.
    pub(crate) fn retain_nav_queue(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        if self.overflow.is_stored() {
            self.overflow.nav_queue.retain(keep);
        }
    }

    /// `Foot+0x5AC`, the navigation list, oldest first.
    pub fn nav_list(&self) -> &[NavTargetRef] {
        &self.overflow.nav_list
    }

    /// `Foot+0x6B1`, the list's loop flag.
    pub(crate) fn nav_list_loops(&self) -> bool {
        self.overflow.nav_list_loops
    }

    /// Unit741F40..741FB6 prepends a moving Drive's next destination without
    /// Queue_Navigation_List's self-reference or empty-list loop rewrites.
    pub(crate) fn prepend_nav_list(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_list.insert(0, target);
    }

    /// Queue_Navigation_List's list writes (`0x004DA0F1..0x004DA157`): the
    /// Foot naming itself on a list that has entries makes it loop instead
    /// of being appended; a target appended to an empty list first clears
    /// the loop.
    pub(crate) fn queue_nav_list(&mut self, target: NavTargetRef, names_self: bool, _: NameNote) {
        let overflow = &mut *self.overflow;
        if names_self && !overflow.nav_list.is_empty() {
            overflow.nav_list_loops = true;
            return;
        }
        if overflow.nav_list.is_empty() {
            overflow.nav_list_loops = false;
        }
        overflow.nav_list.push(target);
    }

    /// After the head is sent: the entry at index 0 is removed (`0x0045ADD0`,
    /// inlined at `0x004DA068..0x004DA094`), whatever the send left there,
    /// and a looping list appends `head` again (`0x004A7FE0`, inlined at
    /// `0x004DA096..0x004DA0D8`).
    pub(crate) fn rotate_nav_list(&mut self, head: NavTargetRef, _: NameNote) {
        if !self.overflow.is_stored() {
            return;
        }
        let overflow = &mut *self.overflow;
        if !overflow.nav_list.is_empty() {
            overflow.nav_list.remove(0);
        }
        if overflow.nav_list_loops {
            overflow.nav_list.push(head);
        }
    }

    /// The list's DynamicVectorClass Clear (vt+0xC): `0x004DA1C0` and its
    /// inlined copies. The loop flag stays.
    pub(crate) fn clear_nav_list(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_list.clear();
        }
    }

    /// Keep only the list entries `keep` accepts.
    pub(crate) fn retain_nav_list(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        if self.overflow.is_stored() {
            self.overflow.nav_list.retain(keep);
        }
    }

    /// A fixture's navigation list and loop flag.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_list_for_test(&mut self, nav_list: Vec<NavTargetRef>, loops: bool) {
        NameNote::fixture();
        if !nav_list.is_empty() || loops || self.overflow.is_stored() {
            self.overflow.nav_list = nav_list;
            self.overflow.nav_list_loops = loops;
        }
    }

    /// A deferred class-setter call is owed; see the field.
    pub(crate) fn pending_destination_setter(&self) -> bool {
        self.pending_destination_setter
    }

    /// A mission restore owes the class setter's call with the restored
    /// NavCom (`FootClass::Restore_Mission`'s vt+0x480 at `0x004D8F99`), which
    /// Rust makes at the object's next Process entry.
    pub(crate) fn owe_destination_setter(&mut self) {
        self.pending_destination_setter = true;
    }

    /// Arrival ends the order the owed call would have resumed.
    pub(crate) fn settle_destination_setter(&mut self) {
        self.pending_destination_setter = false;
    }

    /// Whether a call is owed for `crate::sim::movement::track_path::complete_pending_order`.
    pub(crate) fn destination_setter_owed(&self) -> bool {
        self.pending_destination_setter
    }

    /// Take the owed call for `crate::sim::movement::track_path::complete_pending_order` to make.
    pub(crate) fn take_destination_setter(&mut self) -> bool {
        std::mem::take(&mut self.pending_destination_setter)
    }

    /// A fixture's owed call.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_pending_destination_setter_for_test(&mut self, pending: bool) {
        self.pending_destination_setter = pending;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn path_threat_coefficient_for_test(&self) -> crate::util::native_x87::NativeF64Bits {
        self.path_threat_coefficient()
    }

    /// Retained Foot+530 input to4DC760. Team AvoidThreats overrides this
    /// value at the getter; it does not mutate the stored coefficient.
    pub(crate) const fn path_threat_coefficient(&self) -> crate::util::native_x87::NativeF64Bits {
        self.threat_avoidance_coefficient
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_threat_coefficient_for_team_for_test(
        &self,
        avoids_threats: bool,
    ) -> crate::util::native_x87::NativeF64Bits {
        self.path_threat_coefficient_for_team(avoids_threats)
    }

    /// Foot4DC760 reads its TeamType+F2 override without changing Foot+530.
    /// Original reader/getter controls: astar_threat_inputs.{py,json}.
    pub(crate) fn path_threat_coefficient_for_team(
        &self,
        avoids_threats: bool,
    ) -> crate::util::native_x87::NativeF64Bits {
        if avoids_threats {
            crate::util::native_x87::NativeF64Bits::ONE
        } else {
            self.path_threat_coefficient()
        }
    }

    /// Successful FootUnlimbo4D72F4's sole type-to-object copy. Failed early
    /// placement and failed Mark must retain constructor or prior Load state.
    pub(crate) fn retain_threat_avoidance_after_unlimbo(
        &mut self,
        coefficient: crate::util::native_x87::NativeF64Bits,
    ) {
        self.threat_avoidance_coefficient = coefficient;
    }
}

/// Pixels Walk Move_To lifts a bridge destination (`0x0075AD4D MOV ECX,0x3C`).
const WALK_BRIDGE_LIFT_PIXELS: i32 = 60;

/// Drive Stop_Moving 0x4AFE00 and Ship 0x69F510 clamp the class target
/// fraction to the float 0.3 at 0x7E6240 / 0x7F1308 (identical bodies).
const TRACK_STOP_TARGET_FRACTION: crate::util::native_x87::NativeF64Bits =
    crate::util::native_x87::NativeF64Bits::from_bits(0x3fd3_3333_4000_0000);

/// Accepted Walk75ACB0 destination store. This conversion is independent of
/// HeadTo/OnBridge's416: a bridge cell lifts the destination by
/// `native_pixel_height_leptons(60)` (`0x0075AD52 CALL 0x006D2120`), 414.
/// See walk_head_occupation.json destination rows, including actual Cell+4C.
pub(crate) fn set_walk_destination_coord(
    entity: &mut GameEntity,
    unit_death_counter: crate::sim::animation::UnitDeathCounter,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {
    let Some(kind @ (LocomotorKind::Walk | LocomotorKind::Mech)) =
        entity.locomotor.as_ref().map(|loco| loco.active_kind())
    else {
        return;
    };
    // Both Move_To slots (Walk 75ACBD, Mech 5B008A) check EMP and the
    // two warp bytes. Only Mech checks the Foot's paralysis timer at 5B0099.
    if entity.is_under_emp(unit_death_counter)
        || super::locomotor_owner::owner_is_warping(entity)
        || (kind == LocomotorKind::Mech && entity.parasite.is_paralyzed(binary_frame))
    {
        return;
    }
    let loco = entity
        .locomotor
        .as_mut()
        .expect("installed Move_To receiver");
    let mut coord = coord;
    if (kind == LocomotorKind::Mech || coord != super::foot_coordinate::NULL_COORD)
        && let Some(terrain) = terrain
    {
        let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
        if terrain.native_cell_flags(cell) & 0x100 != 0 {
            coord.z = coord
                .z
                .wrapping_add(crate::util::lepton::native_pixel_height_leptons(
                    WALK_BRIDGE_LIFT_PIXELS,
                ));
        }
    }
    if kind == LocomotorKind::Mech {
        loco.mech_move_to(coord);
    } else {
        loco.set_walk_destination(Some(coord));
    }
}

/// The Foot's Locomotor (`+0x674`) is a `DriveLocomotionClass` (Move_To `0x004AFD40`).
fn is_drive_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Drive))
}

/// The Foot's Locomotor (`+0x674`) is a `ShipLocomotionClass` (Move_To `0x0069F450`).
fn is_ship_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Ship))
}

/// The Foot's Locomotor (`+0x674`) is a `HoverLocomotionClass` (CLSID `0x007E9A40`).
fn is_hover_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Hover))
}

/// `CellClass::GetCoords` (`0x00486840`) of the cell `MapClass::Get_CellClass`
/// (`0x005657A0`) gives for `(rx, ry)` through `cells`, which stamps the
/// query's fallback CellClass on a miss. Z 0 for an unsupported slope
/// ([`CellRef::get_coords`]).
///
/// [`CellRef::get_coords`]: crate::sim::cell_rect::CellRef::get_coords
pub fn target_cell_coord(
    rx: u16,
    ry: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> DriveCoord {
    if let Some(cells) = cells {
        return crate::sim::cell_rect::native_cell_ref(cells, cells.lookup((rx as i16, ry as i16)))
            .get_coords();
    }
    // Map-less fixtures take the centre at Z 0. Every gameplay world (app,
    // headless, replay, sim-bench) comes from a map load.
    let point = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(rx as i16),
            y: i32::from(ry as i16),
        },
        0,
    );
    DriveCoord {
        x: point.x,
        y: point.y,
        z: point.z,
    }
}

/// Cell486840 through an already-retained pointer (virtual+48/+4C).
/// Recover the allocation from the original command coordinate without a Map
/// lookup: a later miss can have moved the shared Dummy, even onto a real
/// cell's coordinate, while its own level and slope still belong to Dummy.
pub(crate) fn retained_cell_coord(
    rx: u16,
    ry: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> DriveCoord {
    let Some(cells) = cells else {
        return target_cell_coord(rx, ry, None);
    };
    let identity = crate::sim::combat::TargetKind::Cell(rx, ry)
        .cell_identity(cells.terrain())
        .expect("Cell target has a Cell allocation identity");
    crate::sim::cell_rect::native_cell_ref(cells, identity).get_coords()
}

/// Shared destination-setter adjustment (Drive4AFD40 / Ship69F450). Each call
/// receives raw caller XYZ, including already elevated Infantry GetCoords.
fn adjusted_destination(
    mut coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    if coord == (DriveCoord { x: 0, y: 0, z: 0 }) {
        return None;
    }
    if let Some(terrain) = terrain {
        let rx = (coord.x / 256) as i16;
        let ry = (coord.y / 256) as i16;
        let cell = terrain.native_cell_identity((rx, ry));
        let structural = terrain.native_cell_flags(cell) & 0x100 != 0;
        if structural {
            use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};
            // VERA's independent deck height replaces the Drive4AFD40 /
            // Ship69F450 bridge lift, keeping the caller's relative Z.
            let lift = terrain
                .corrected_high_bridge_deck_at(cell)
                .and_then(|deck| {
                    super::ground_pose::ground_surface_z_at(
                        [coord.x, coord.y],
                        false,
                        Some(terrain),
                        None,
                    )
                    .map(|ground| i32::from(deck) * GROUND_LEVEL_HEIGHT_LEPTONS - ground)
                })
                .unwrap_or(BRIDGE_DECK_HEIGHT_LEPTONS);
            coord.z = coord.z.wrapping_add(lift);
        }
    }
    Some(coord)
}

/// Native4B05D0..0638 compares the raw target XYZ before calling SetDestination.
/// The committed head is independent and remains owned by movement acceptance.
pub(super) fn refresh_drive_destination_coord(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    let Some(loco) = entity
        .locomotor
        .as_ref()
        .filter(|l| l.has_track_state(TrackFamily::Drive))
    else {
        return false;
    };
    let requested = (coord != (DriveCoord { x: 0, y: 0, z: 0 })).then_some(coord);
    if loco.track_destination(TrackFamily::Drive) == requested {
        return false;
    }
    drive_set_destination(entity, coord, terrain, binary_frame)
}

/// The cell of `BuildingClass::GetDockCoord @ 0x00447B20` for `building`, as
/// `MapClass::operator[](COORD) @ 0x00565730` looks it up: the DOCKING
/// receiver's forced-MOVE_HERE test (`0x0043C91B..0x0043C93A`) and
/// Per_Cell_Process's dock-cell test (`0x0073A3B1..0x0073A437`). For a
/// `Refinery=` type the coordinate is the foundation centre plus 128 leptons
/// east, which for the stock 4x3 foundation is the cell NW+(2,1), beside the
/// pad NW+(3,1) (tools/spatial_oracle/refinery_dock, `nav_on_dock_coord`).
pub fn building_dock_cell(
    entities: &EntityStore,
    building_id: u64,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> Option<(u16, u16)> {
    let coord =
        building_dock_coordinate(entities, building_id, requester, terrain, rules, interner)?;
    let cell = |value: i32| u16::try_from(value / 256).ok();
    Some((cell(coord.x)?, cell(coord.y)?))
}

/// Live GetDockCoord447B20 output shared by cell projection and Building
/// service distance447E00. This remains the one retail-offset coordinate owner.
pub fn building_dock_coordinate(
    entities: &EntityStore,
    building_id: u64,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> Option<DriveCoord> {
    let building = entities.get(building_id)?;
    let object = interner.object_type(building.type_ref(), rules)?;
    super::building_coordinate::dock_coordinate(
        super::ground_pose::object_location(building, terrain),
        super::ground_pose::object_get_coords(building, terrain),
        object,
        &building.seldom.radio_contacts,
        requester,
        || {
            let id = requester.ok_or("Bunker dock coordinate needs a requester")?;
            let entity = entities
                .get(id)
                .ok_or_else(|| format!("Dock requester {id} disappeared"))?;
            Ok(super::ground_pose::object_get_coords(entity, terrain))
        },
    )
    .ok()
}

/// Resolve the live receiver behind a non-null NavCom: the object's store and
/// kind decide its coordinate, as its own virtual does natively. A dangling ID
/// is not NULL.
pub fn nav_target_coordinate(
    target: NavTargetRef,
    requester: Option<u64>,
    entity_store: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Result<DriveCoord, String> {
    let id = match target {
        NavTargetRef::Cell { rx, ry } => {
            return Ok(retained_cell_coord(
                rx,
                ry,
                terrain
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            ));
        }
        NavTargetRef::Object { id } => id,
    };
    let entities = entity_store;
    let Some(entity) = entities.get(id) else {
        // Terrain7F522C+4C is Object4104F0, which forwards virtual+48;
        // the requester does not alter its retained coordinate.
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        return super::ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Entity(id),
            entity_store,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        )
        .ok_or_else(|| format!("NavCom coordinate target {id} disappeared"));
    };
    object_navigation_coordinate(entity, requester, terrain, rules, || {
        let id = requester.expect("Bunker only reads a non-null requester");
        let entity = entities
            .get(id)
            .ok_or_else(|| format!("Navigation requester {id} disappeared"))?;
        Ok(super::ground_pose::object_get_coords(entity, terrain))
    })
}

/// A live object's virtual+4C coordinate: Building `0x00447E90` (its type's
/// dock policy, which reads the requester only for a Bunker) or Foot
/// `0x004DBDF0` (its tube exit, else its locomotor's retained head).
pub(crate) fn object_navigation_coordinate(
    entity: &GameEntity,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    requester_coordinate: impl FnOnce() -> Result<DriveCoord, String>,
) -> Result<DriveCoord, String> {
    let id = entity.stable_id();
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        let (rules, interner) =
            rules.ok_or_else(|| format!("Building {id} navigation requires type data"))?;
        let object = interner
            .object_type(entity.type_ref(), rules)
            .ok_or_else(|| format!("Building {id} navigation type disappeared"))?;
        return super::building_coordinate::navigation_coordinate(
            super::ground_pose::object_location(entity, terrain),
            super::ground_pose::object_get_coords(entity, terrain),
            object,
            &entity.seldom.radio_contacts,
            requester,
            requester_coordinate,
        );
    }
    super::foot_coordinate::navigation_coordinate(entity, terrain)
}

impl crate::sim::world::Simulation {
    /// Query the existing virtual+4C navigation owner with the actual requester.
    /// Unlike Object+48, a moving Foot can return its retained head or tube exit;
    /// Buildings retain their requester/type-dependent coordinate policy.
    /// Radar6567F4 passes a null requester before its own signed cell clamp.
    pub fn navigation_target_coordinate(
        &self,
        target: NavTargetRef,
        requester: Option<u64>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<DriveCoord, String> {
        navigation_target_coordinate(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            target,
            requester,
            rules,
        )
    }
}

/// Query the existing virtual+4C navigation owner with the actual requester.
/// Unlike Object+48, a moving Foot can return its retained head or tube exit;
/// Buildings retain their requester/type-dependent coordinate policy.
/// Radar6567F4 passes a null requester before its own signed cell clamp.
pub fn navigation_target_coordinate(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: NavTargetRef,
    requester: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<DriveCoord, String> {
    nav_target_coordinate(
        target,
        requester,
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )
}

/// Cell callers of the shared non-null destination owner. Object callers
/// capture their receiver's +4C through `nav_target_coordinate` instead.
#[cfg(test)]
pub(crate) fn set_destination_internal_cell(
    entity: &mut GameEntity,
    target: (u16, u16),
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    let coord = target_cell_coord(
        target.0,
        target.1,
        resolved_terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    );
    set_destination_internal_coord(
        entity,
        crate::sim::animation::UnitDeathCounter::default(),
        NavTargetRef::cell(target.0, target.1),
        coord,
        resolved_terrain,
        binary_frame,
    )
}

/// Foot4D9510/4D9628 publishes the reference and dispatches its captured +4C
/// coordinate. Cell and object orders reach the same active locomotor owner;
/// `binary_frame` is the locomotor Move_To paralysis clock. True when Hover's
/// Move_To still owes `Simulation::hover_move_to_path_step`.
pub(crate) fn set_destination_internal_coord(
    entity: &mut GameEntity,
    unit_death_counter: crate::sim::animation::UnitDeathCounter,
    target: NavTargetRef,
    coord: DriveCoord,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    publish_nav_com(entity, target);

    if is_drive_locomotor(entity) {
        drive_set_destination(entity, coord, resolved_terrain, binary_frame);
    } else if is_ship_locomotor(entity) {
        ship_set_destination(entity, coord, resolved_terrain, binary_frame);
    } else {
        use super::hover::HoverMoveTo;
        // 0x004D95B3..0x004D9601: ahead of Hover's Move_To an expired +640
        // restarts for one frame, so Path_And_Arrival's gate
        // (0x00516621..0x00516645) refuses the search inside the order. The
        // setter's tail (`DestinationTiming::accept`) zeroes the timer, and
        // the first search is the next Process's.
        if is_hover_locomotor(entity)
            && entity
                .navigation
                .path_runtime()
                .movement_timer()
                .expired(binary_frame as i32)
        {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(binary_frame, 1);
        }
        match super::hover::hover_move_to(entity, coord, resolved_terrain, binary_frame) {
            HoverMoveTo::PathStepOwed => return true,
            HoverMoveTo::Done => {}
            HoverMoveTo::NotHover => set_walk_destination_coord(
                entity,
                unit_death_counter,
                coord,
                resolved_terrain,
                binary_frame,
            ),
        }
    }
    false
}

/// Foot4D94C7/4D9510: NavComAux cleared and the reference published, before
/// the locomotor dispatch; a non-null destination then releases the Fire
/// system link (`0x004D954B`). The Foot+0x6AC skip (4D9607) stops after this,
/// and a Teleport owner's Move_To is dispatched by the Unit setter.
pub(crate) fn publish_nav_com(entity: &mut GameEntity, target: NavTargetRef) {
    let note = entity.note_names();
    entity.navigation.publish_nav_com(Some(target), note);
    entity.release_fire_particle_system();
}

/// Foot4D94C7/4D9510 NULL reference publication, before locomotor Stop.
pub(super) fn publish_null_nav_com(entity: &mut GameEntity) {
    let note = entity.note_names();
    entity.navigation.publish_nav_com(None, note);
}

fn drive_set_destination(
    entity: &mut GameEntity,
    destination: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    // Drive4AFD5E calls FootIsParalyzed4DE770 before destination/map access,
    // including a zero Move_To. Refusal retains Foot's NavCom/timer writes.
    // Owner warp bytes follow at4AFD71/80; vt+0x37C (4AFD4B, EMP or a Unit's
    // death counter) is still unported, as for Process_Movement (track_fresh).
    // Original whole-call comparisons: tools/spatial_oracle/track_destination.
    if entity.parasite.is_paralyzed(binary_frame)
        || super::locomotor_owner::owner_is_warping(entity)
    {
        return false;
    }
    let destination = adjusted_destination(destination, terrain);
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    loco.ensure_installed_track_state();
    // Native4AFD40 writes destination only. Accepted movement owns Head_To.
    loco.store_track_destination(TrackFamily::Drive, destination)
}

/// ILocomotion +0x44 Move_To of the active Drive/Ship instance without the
/// Foot setter (Drive 0x4AFD40 / Ship 0x69F450): the outer Process's NavCom
/// reissue (0x4B09A3 / 0x6A006C) calls it directly. Paralysis and warp
/// admission belong to the shared destination setters below.
pub(super) fn track_move_to(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {
    if is_drive_locomotor(entity) {
        drive_set_destination(entity, coord, terrain, binary_frame);
    } else if is_ship_locomotor(entity) {
        ship_set_destination(entity, coord, terrain, binary_frame);
    }
}

/// The class-local writes of ILocomotion +0x48 Stop_Moving for Drive, Ship
/// and Hover. The simulation dispatcher stops linked cars before this point.
/// NavCom and the committed head are untouched.
pub fn track_stop_moving(entity: &mut GameEntity) -> bool {
    if is_drive_locomotor(entity) {
        drive_stop_moving(entity);
    } else if is_ship_locomotor(entity) {
        ship_stop_moving(entity);
    } else {
        return super::hover::hover_stop_moving(entity);
    }
    true
}

/// Process_Drive_Track and Stop_Moving (Drive 4B1228/4AFE4D, Ship
/// 6A08F0/69F55D) walk Unit+6C8 anew after each callback. Both skip a
/// self-linked successor. Break longer cycles from malformed map/save data.
pub(super) struct TrackFollowers {
    first: Option<u64>,
    current: u64,
    seen: std::collections::BTreeSet<u64>,
}

impl TrackFollowers {
    pub(super) fn new(head: u64, first: u64) -> Self {
        Self {
            first: Some(first),
            current: head,
            seen: std::collections::BTreeSet::from([head]),
        }
    }

    pub(super) fn next(&mut self, entities: &EntityStore) -> Option<u64> {
        let id = if let Some(first) = self.first.take() {
            first
        } else {
            let next = entities.get(self.current)?.unit_follower()?;
            if entities.get(next)?.unit_follower() == Some(next) {
                return None;
            }
            next
        };
        if !self.seen.insert(id) {
            return None;
        }
        self.current = id;
        Some(id)
    }
}

fn drive_stop_moving(entity: &mut GameEntity) {
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();
    // 0x4AFE00 clamps the class target fraction (+0x50), then clears only
    // the destination; the head (+0x40) may continue to its endpoint.
    // The locomotor host has already stopped linked cars.
    if let Some(target) = loco.track_target_fraction_native(TrackFamily::Drive) {
        loco.store_track_target_fraction_native(
            TrackFamily::Drive,
            stopped_target_fraction(target),
        );
    }
    loco.store_track_destination(TrackFamily::Drive, None);
    // Foot+578 is retained here. The common Process tail4B0828 owns its
    // eventual zero, after the destination/head/path gates (track_turn).
}

fn ship_set_destination(
    entity: &mut GameEntity,
    destination: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {
    // Ship69F46E calls FootIsParalyzed4DE770 before even a zero destination
    // write. Warp gates69F481/90 follow; Stop69F510 is a separate entry.
    if entity.parasite.is_paralyzed(binary_frame)
        || super::locomotor_owner::owner_is_warping(entity)
    {
        return;
    }
    let destination = adjusted_destination(destination, terrain);
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();
    // Ship's Move_To slot writes only +0x30. The committed +0x3C head is
    // selected later by Process_Movement from the owner's path.
    loco.store_track_destination(TrackFamily::Ship, destination);
}

fn ship_stop_moving(entity: &mut GameEntity) {
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();
    // Ship Stop_Moving clamps the class-owned target fraction, then clears
    // only +0x30. A committed head may continue to its track endpoint.
    if let Some(target) = loco.track_target_fraction_native(TrackFamily::Ship) {
        loco.store_track_target_fraction_native(TrackFamily::Ship, stopped_target_fraction(target));
    }
    loco.store_track_destination(TrackFamily::Ship, None);
    // Foot+578 is retained here. The common Process tail 0x69FEF0 owns its
    // eventual zero, after the destination/head/path gates (track_turn).
}

/// FootClass::Set_Destination_Internal calls the installed ground
/// locomotor's Move_To (0x004D965D). Hover's immediate path step belongs
/// to that call, for both Infantry and Unit receivers: this answers
/// whether it follows, and the caller runs it
/// ([`Simulation::hover_move_to_path_step`]).
#[must_use = "run the Hover path step when true (hover_move_to_path_step)"]
pub(super) fn ground_foot_move_to(
    entities: &mut EntityStore,
    map: &WorldMap,
    binary_frame: u32,
    id: u64,
    requested: NavTargetRef,
    coord: DriveCoord,
) -> bool {
    let unit_death_counter = entities.unit_death_counter(id).unwrap_or_default();
    let Some(actor) = entities.get_mut(id) else {
        return false;
    };
    set_destination_internal_coord(
        actor,
        unit_death_counter,
        requested,
        coord,
        map.resolved_terrain.as_ref(),
        binary_frame,
    )
}

/// Foot4D94B0 clears NavComAux before its three nonnull admission gates:
/// a Magnetron-lifted object (`+0x6AD`), a passenger of an open transport
/// (`+0x82`) and a bunkered vehicle (`+0x2E4`) take no destination. An
/// admitted one lets go of any object it holds aloft (`0x004D9509`,
/// [`crate::sim::world::Simulation::release_locomotor`]) before NavCom is
/// written: this leaves the release as its last act
/// ([`CallFollowUp::ReleaseLift`]), which the world caller makes when its
/// call returns. Class
/// preprocessing precedes this call; publication, locomotor dispatch and
/// accepted timers follow it. Retained-particle cleanup still requires
/// its missing native owner and is not implied here.
pub(crate) fn begin_foot_destination(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
    nonnull: bool,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let refused = nonnull
        && (entity.lift.swap_active()
            || entity.passenger_role().in_open_transport()
            || entity.bunker.link().installed_in().is_some());
    let holds = entity.lift.target().is_some();
    entities.get_mut(id).unwrap().navigation.clear_nav_com_aux();
    if refused {
        return false;
    }
    // The release is the admission's last act: left for the world caller
    // ([`CallFollowUp::ReleaseLift`]), which makes it when its
    // call returns, before it writes NavCom.
    if nonnull && holds {
        call_follow_ups.push(CallFollowUp::ReleaseLift { id });
    }
    true
}

impl crate::sim::world::Simulation {
    /// Foot's `Set_Destination` with a NULL target (`0x004D94B0`), where every
    /// class setter's null arm ends: Unit's at `0x0074314F`, Infantry's at
    /// `0x0051B1D2` and Aircraft's at once (`0x0041AA8B` -> `0x0041ADAC`).
    /// - NavComAux (`0x004D94C7`) and NavCom (`0x004D9510`) clear.
    /// - A lifted object a Magnetron still holds loses both links and may end
    ///   its lift (`0x004D9518..0x004D953F`, [`ObjectSubstrate::lifted_null_destination`](crate::sim::world::ObjectSubstrate::lifted_null_destination)).
    /// - An Aircraft (What_Am_I 2) whose current (`+0xAC`) or queued
    ///   (`+0xB4`) mission is Attack and which holds a TarCom (`+0x2B4`) skips
    ///   the locomotor Stop (`0x004D9672..0x004D969C`): its Fly flies on.
    /// - Otherwise the active locomotor's `Stop_Moving` runs (`0x004D96B9`,
    ///   [`locomotor_stop_moving`]) and NavCom is cleared again
    ///   (`0x004D96BC`), so a re-target's NavCom does not survive. A stop
    ///   that left the world a follow-up leaves this clear and the timer
    ///   tail behind it
    ///   ([`CallFollowUp::FootNullTail`](crate::sim::world::CallFollowUp::FootNullTail)).
    /// - The timer tail (`0x004D96C2..0x004D9707`) follows either way.
    ///
    /// The caller's class prelude runs first.
    #[cfg(test)]
    pub(crate) fn foot_null_destination(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        foot_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// Foot's `Set_Destination` with a NULL target (`0x004D94B0`), where every
/// class setter's null arm ends: Unit's at `0x0074314F`, Infantry's at
/// `0x0051B1D2` and Aircraft's at once (`0x0041AA8B` -> `0x0041ADAC`).
/// - NavComAux (`0x004D94C7`) and NavCom (`0x004D9510`) clear.
/// - A lifted object a Magnetron still holds loses both links and may end
///   its lift (`0x004D9518..0x004D953F`, [`ObjectSubstrate::lifted_null_destination`](crate::sim::world::ObjectSubstrate::lifted_null_destination)).
/// - An Aircraft (What_Am_I 2) whose current (`+0xAC`) or queued
///   (`+0xB4`) mission is Attack and which holds a TarCom (`+0x2B4`) skips
///   the locomotor Stop (`0x004D9672..0x004D969C`): its Fly flies on.
/// - Otherwise the active locomotor's `Stop_Moving` runs (`0x004D96B9`,
///   [`locomotor_stop_moving`]) and NavCom is cleared again
///   (`0x004D96BC`), so a re-target's NavCom does not survive. A stop
///   that left the world a follow-up leaves this clear and the timer
///   tail behind it
///   ([`CallFollowUp::FootNullTail`](crate::sim::world::CallFollowUp::FootNullTail)).
/// - The timer tail (`0x004D96C2..0x004D9707`) follows either way.
///
/// The caller's class prelude runs first.
pub(crate) fn foot_null_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::sim::mission::{MissionId, MissionType};
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    publish_null_nav_com(entity);
    substrate.lifted_null_destination(id);
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let attack = MissionId::from_known(MissionType::Attack);
    let attacking_aircraft = entity.category() == crate::map::entities::EntityCategory::Aircraft
        && (entity.mission.current() == attack || entity.mission.queued() == attack)
        && entity.attack_target.target().is_some();
    if !attacking_aircraft {
        let left = substrate.call_follow_ups.len();
        locomotor_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )
        .unwrap_or_else(|cause| panic!("Foot null destination {id}: {cause}"));
        if substrate.call_follow_ups.len() > left {
            substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::FootNullTail { id });
            return;
        }
        if let Some(entity) = substrate.entities.get_mut(id) {
            let note = entity.note_names();
            entity.navigation.store_nav_com(None, note);
        }
    }
    let timing = super::DestinationTiming::from_rules(session.binary_frame(), rules);
    if let Some(entity) = substrate.entities.get_mut(id) {
        timing.accept(entity);
    }
}

impl crate::sim::world::Simulation {
    /// `Stop_Moving` (ILocomotion `+0x48`) of the owner's active locomotor, as
    /// Foot's null destination calls it (`0x004D96B9`) and as Foot's
    /// `Stop_Driver` is (`0x004D55C0`: the Unit and Aircraft vtable `+0x500`,
    /// and the tail of Infantry's `0x0051DAF0`):
    /// - Drive `0x004AFE00`, Ship `0x0069F510` and Hover `0x00516320`
    ///   ([`track_stop_moving`]);
    /// - Walk `0x0075ADA0` (`crate::sim::movement::walk_path::walk_stop_moving`);
    /// - Jumpjet `0x0054B4D0` (`crate::sim::movement::jumpjet_movement::jumpjet_stop_moving`), which
    ///   re-targets a moving owner to the passable cell nearest it;
    /// - Teleport `0x00718230`
    ///   ([`teleport_stop_moving`](super::teleport_movement::teleport_stop_moving));
    /// - Fly `0x004CCFD0` (`crate::sim::world::fly_orders::fly_stop_moving`), which re-targets a
    ///   moving aircraft through its own class setter;
    /// - Rocket `0x006633C0`, an empty body (`RET 4`);
    /// - Tunnel `0x00728C00` (`crate::sim::movement::tunnel_process::tunnel_stop_moving`), which
    ///   re-targets an owner travelling underground far from its destination.
    ///
    /// The Jumpjet's needs the map and the Fly's the rules; a world without
    /// them leaves the owner as it was. What the Fly, Jumpjet and Tunnel
    /// stops do to damage or the aircraft setter they leave for the world
    /// ([`CallFollowUp`](crate::sim::world::CallFollowUp)): the caller holding
    /// the world applies it as its call returns.
    #[cfg(test)]
    pub(crate) fn locomotor_stop_moving(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), String> {
        locomotor_stop_moving(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// `Stop_Moving` (ILocomotion `+0x48`) of the owner's active locomotor, as
/// Foot's null destination calls it (`0x004D96B9`) and as Foot's
/// `Stop_Driver` is (`0x004D55C0`: the Unit and Aircraft vtable `+0x500`,
/// and the tail of Infantry's `0x0051DAF0`):
/// - Drive `0x004AFE00`, Ship `0x0069F510` and Hover `0x00516320`
///   ([`track_stop_moving`]);
/// - Walk `0x0075ADA0` (`crate::sim::movement::walk_path::walk_stop_moving`);
/// - Jumpjet `0x0054B4D0` (`crate::sim::movement::jumpjet_movement::jumpjet_stop_moving`), which
///   re-targets a moving owner to the passable cell nearest it;
/// - Teleport `0x00718230`
///   ([`teleport_stop_moving`](super::teleport_movement::teleport_stop_moving));
/// - Fly `0x004CCFD0` (`crate::sim::world::fly_orders::fly_stop_moving`), which re-targets a
///   moving aircraft through its own class setter;
/// - Rocket `0x006633C0`, an empty body (`RET 4`);
/// - Tunnel `0x00728C00` (`crate::sim::movement::tunnel_process::tunnel_stop_moving`), which
///   re-targets an owner travelling underground far from its destination.
///
/// The Jumpjet's needs the map and the Fly's the rules; a world without
/// them leaves the owner as it was. What the Fly, Jumpjet and Tunnel
/// stops do to damage or the aircraft setter they leave for the world
/// ([`CallFollowUp`](crate::sim::world::CallFollowUp)): the caller holding
/// the world applies it as its call returns.
pub(crate) fn locomotor_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    if let Some(cars) = train_cars_to_stop(&substrate.entities, &*interner, id, rules) {
        // A car normally has its follower byte set. A change of owner can
        // clear it; that car then stops its own followers before itself.
        // Use explicit frames so a long chain never consumes the call stack.
        let mut pending = vec![(id, cars)];
        let mut expanded = std::collections::BTreeSet::from([id]);
        while let Some((engine, cars)) = pending.last_mut() {
            if let Some(car) = cars.next(&substrate.entities) {
                if let Some(followers) =
                    train_cars_to_stop(&substrate.entities, &*interner, car, rules)
                    && expanded.insert(car)
                {
                    pending.push((car, followers));
                } else {
                    stop_active_locomotor(
                        playfield_bounds,
                        playfield_size_height,
                        object_placement_scope_depth,
                        substrate,
                        interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        rng,
                        fog,
                        alliances,
                        lifecycle_test_events,
                        sounds,
                        teams,
                        houses,
                        zone_grid,
                        path_grid_slot,
                        resolved_terrain,
                        shared_cell_dummy,
                        overlays,
                        ares_firestorm,
                        triggers,
                        car,
                        rules,
                    )?;
                }
            } else {
                stop_active_locomotor(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    rng,
                    fog,
                    alliances,
                    lifecycle_test_events,
                    sounds,
                    teams,
                    houses,
                    zone_grid,
                    path_grid_slot,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlays,
                    ares_firestorm,
                    triggers,
                    *engine,
                    rules,
                )?;
                pending.pop();
            }
        }
        Ok(())
    } else {
        stop_active_locomotor(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )
    }
}

/// Drive 4AFE0C..4AFE57 / Ship 69F51C..69F567: a nonzero committed
/// HeadToCoord, IsTrain and a clear Unit follower byte dispatch a Stop
/// through every linked car's currently installed locomotor.
fn train_cars_to_stop(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<TrackFollowers> {
    let unit = entities.get(id)?;
    let first = unit.unit_follower()?;
    if unit.is_unit_follower() || !interner.object_type(unit.type_ref(), rules)?.is_train {
        return None;
    }
    let locomotor = unit.locomotor.as_ref()?;
    let family = TrackFamily::from_kind(locomotor.active_kind())?;
    let head = locomotor.track_head(family)?;
    (head.x != 0 || head.y != 0 || head.z != 0).then(|| TrackFollowers::new(id, first))
}

fn stop_active_locomotor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return Ok(());
    };
    let Some(kind) = entity.locomotor.as_ref().map(|loco| loco.active_kind()) else {
        return Ok(());
    };
    match kind {
        LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover => {
            track_stop_moving(entity);
        }
        LocomotorKind::Walk | LocomotorKind::Mech => walk_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )?,
        LocomotorKind::Jumpjet => {
            if !jumpjet_stop_moving(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                &*interner,
                terrain_objects,
                rng,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                session.binary_frame(),
                id,
                rules,
            ) {
                log::debug!("Jumpjet {id} Stop_Moving lacks the map or rules");
            }
        }
        LocomotorKind::Teleport => super::teleport_movement::teleport_stop_moving(entity),
        LocomotorKind::Fly => {
            if !fly_stop_moving(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                rng,
                lifecycle_test_events,
                teams,
                houses,
                zone_grid,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                overlays,
                id,
                rules,
            ) {
                log::debug!("Fly {id} Stop_Moving lacks the rules");
            }
        }
        LocomotorKind::Rocket => {}
        LocomotorKind::Tunnel => tunnel_stop_moving(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            terrain_objects,
            zone_grid,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            overlays,
            session.binary_frame(),
            id,
        ),
    }
    Ok(())
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_destination_tests.rs"]
mod native_destination_tests;

#[cfg(all(test, tests_sim_movement))]
mod nav_overflow_tests {
    use super::*;

    #[test]
    fn sparse_nav_overflow_preserves_wire_layout_and_allocation_discipline() {
        let mut nav = NavigationState::default();
        assert!(!nav.overflow.is_stored());
        assert_eq!(nav.nav_com_aux(), None);
        assert_eq!(nav.suspended_nav_com(), None);
        assert!(nav.nav_queue().is_empty());
        assert!(nav.nav_list().is_empty());
        assert!(!nav.nav_list_loops());

        // Reading/clearing default fields never allocates overflow.
        nav.clear_nav_queue();
        nav.clear_nav_list();
        nav.retain_nav_list(|_| true);
        assert!(!nav.overflow.is_stored());

        // Wire round-trip of default state preserves exact field names and stays unallocated.
        let json = serde_json::to_value(&nav).unwrap();
        assert!(json.get("nav_com_aux").is_some());
        assert!(json.get("suspended_nav_com").is_some());
        assert!(json.get("nav_queue").is_some());
        assert!(json.get("nav_list").is_some());
        assert!(json.get("nav_list_loops").is_some());
        let restored_default: NavigationState = serde_json::from_value(json).unwrap();
        assert!(!restored_default.overflow.is_stored());
        assert_eq!(restored_default, nav);

        // Populated overflow survives binary and JSON round-trips.
        nav.set_nav_com_aux_for_test(Some(NavTargetRef::cell(3, 4)));
        nav.set_suspended_nav_com_for_test(Some(NavTargetRef::object(77)));
        nav.set_nav_queue_for_test(vec![NavTargetRef::cell(8, 9)]);
        nav.set_nav_list_for_test(vec![NavTargetRef::cell(10, 11)], true);
        assert!(nav.overflow.is_stored());

        let bytes = crate::util::save_codec::serialize(&nav).unwrap();
        let restored: NavigationState = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.overflow.is_stored());
        assert_eq!(restored, nav);

        // `rotate_nav_list` loops cleanly when stored, and is a no-op without
        // allocating when unallocated; `suspend_nav_com` with no nav_com never allocates.
        let mut looping = nav.clone();
        looping.set_nav_list_for_test(
            vec![NavTargetRef::cell(1, 2), NavTargetRef::cell(3, 4)],
            true,
        );
        looping.rotate_nav_list(NavTargetRef::cell(1, 2), NameNote::fixture());
        assert_eq!(
            looping.nav_list(),
            &[NavTargetRef::cell(3, 4), NavTargetRef::cell(1, 2)]
        );
        let mut empty = NavigationState::default();
        empty.rotate_nav_list(NavTargetRef::cell(1, 2), NameNote::fixture());
        empty.suspend_nav_com();
        assert!(!empty.overflow.is_stored());

        // Clearing all overflow fields back to default compares and hashes equal
        // to an unallocated NavigationState and deserializes unallocated.
        let mut cleared = nav;
        cleared.set_nav_com_aux_for_test(None);
        cleared.clear_suspended_nav_com();
        cleared.clear_nav_queue();
        cleared.set_nav_list_for_test(Vec::new(), false);
        assert_eq!(cleared, NavigationState::default());
        let hash_of = |value: &NavigationState| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            value.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash_of(&cleared), hash_of(&NavigationState::default()));
        let cleared_bytes = crate::util::save_codec::serialize(&cleared).unwrap();
        let cleared_restored: NavigationState =
            crate::util::save_codec::deserialize(&cleared_bytes).unwrap();
        assert!(!cleared_restored.overflow.is_stored());
        assert_eq!(cleared_restored, NavigationState::default());
    }
}

/// Stop4AFEA4/69F5B4 always spills the selected value. TEST AH,1 keeps
/// Less/Unordered, and Equal/Greater selects the promoted-float floor.
fn stopped_target_fraction(
    target: crate::util::native_x87::NativeF64Bits,
) -> crate::util::native_x87::NativeF64Bits {
    use crate::util::native_x87::{
        MaskedX87Chop53 as X,
        MaskedX87Ordering::{Less, Unordered},
    };
    let target = X::load_f64(target);
    let floor = X::load_f64(TRACK_STOP_TARGET_FRACTION);
    X::store_f64_masked_chop(if matches!(X::compare(target, floor), Less | Unordered) {
        target
    } else {
        floor
    })
}
