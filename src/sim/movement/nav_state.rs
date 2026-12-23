//! Per-unit navigation destination, queue, navigation list, and path-runtime component state.

use crate::sim::authority_tokens::NameNote;
use crate::sim::cell_neighbors_state::FootNeighborState;
use crate::sim::components::{FootPathQueue, FootPathRuntime, NavTargetRef};
use crate::util::native_x87::NativeF64Bits;

/// Cold/rare navigation fields kept out of line behind a `Sparse` pointer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct NavOverflow {
    nav_com_aux: Option<NavTargetRef>,
    suspended_nav_com: Option<NavTargetRef>,
    nav_queue: Vec<NavTargetRef>,
    nav_list: Vec<NavTargetRef>,
    nav_list_loops: bool,
    /// The coefficient an unlimbo retains for path threat avoidance. Only
    /// a few objects ever hold one other than positive zero.
    threat_avoidance_coefficient: NativeF64Bits,
}

static DEFAULT_NAV_OVERFLOW: NavOverflow = NavOverflow {
    nav_com_aux: None,
    suspended_nav_com: None,
    nav_queue: Vec::new(),
    nav_list: Vec::new(),
    nav_list_loops: false,
    threat_avoidance_coefficient: default_threat_avoidance_coefficient(),
};

impl Default for NavOverflow {
    fn default() -> Self {
        DEFAULT_NAV_OVERFLOW.clone()
    }
}

impl crate::util::sparse::SparseDefault for NavOverflow {
    fn sparse_default() -> &'static Self {
        &DEFAULT_NAV_OVERFLOW
    }
}

/// Per-unit navigation state: neighbor history, path runtime/replay, NavCom,
/// auxiliary/suspended slots, NavQueue, NavList, and threat avoidance
/// coefficient. The rare ones live in the out-of-line [`NavOverflow`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NavigationState {
    neighbor_state: FootNeighborState,
    path_runtime: FootPathRuntime,
    path_replay: FootPathQueue,
    nav_com: Option<NavTargetRef>,
    overflow: crate::util::sparse::Sparse<NavOverflow>,
    pending_destination_setter: bool,
}

#[derive(serde::Serialize)]
#[serde(rename = "NavigationState")]
struct NavigationStateWireRef<'a> {
    neighbor_state: &'a FootNeighborState,
    path_runtime: &'a FootPathRuntime,
    path_replay: &'a FootPathQueue,
    nav_com_aux: Option<NavTargetRef>,
    nav_com: Option<NavTargetRef>,
    suspended_nav_com: Option<NavTargetRef>,
    nav_queue: &'a [NavTargetRef],
    nav_list: &'a [NavTargetRef],
    nav_list_loops: bool,
    pending_destination_setter: bool,
    threat_avoidance_coefficient: NativeF64Bits,
}

#[derive(serde::Deserialize)]
#[serde(rename = "NavigationState")]
struct NavigationStateWire {
    #[serde(default)]
    neighbor_state: FootNeighborState,
    #[serde(default)]
    path_runtime: FootPathRuntime,
    #[serde(default)]
    path_replay: FootPathQueue,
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
    threat_avoidance_coefficient: NativeF64Bits,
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
            threat_avoidance_coefficient: self.overflow.threat_avoidance_coefficient,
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
            threat_avoidance_coefficient: wire.threat_avoidance_coefficient,
        });
        Ok(Self {
            neighbor_state: wire.neighbor_state,
            path_runtime: wire.path_runtime,
            path_replay: wire.path_replay,
            nav_com: wire.nav_com,
            overflow,
            pending_destination_setter: wire.pending_destination_setter,
        })
    }
}

const fn default_threat_avoidance_coefficient() -> NativeF64Bits {
    NativeF64Bits::POSITIVE_ZERO
}

impl Default for NavigationState {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl NavigationState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_overflow_for_test(&self) -> bool {
        self.overflow.is_stored()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_neighbor_state_for_test(&mut self, value: FootNeighborState) {
        self.neighbor_state = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_replay_for_test(&mut self, value: FootPathQueue) {
        self.path_replay = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_runtime_for_test(&mut self, value: FootPathRuntime) {
        self.path_runtime = value;
    }

    pub fn neighbor_state(&self) -> &FootNeighborState {
        &self.neighbor_state
    }

    pub fn neighbor_state_mut(&mut self) -> &mut FootNeighborState {
        &mut self.neighbor_state
    }

    pub fn path_runtime(&self) -> &FootPathRuntime {
        &self.path_runtime
    }

    pub fn path_runtime_mut(&mut self) -> &mut FootPathRuntime {
        &mut self.path_runtime
    }

    pub fn path_replay(&self) -> &FootPathQueue {
        &self.path_replay
    }

    pub fn path_replay_mut(&mut self) -> &mut FootPathQueue {
        &mut self.path_replay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_runtime_mut_for_test(&mut self) -> &mut FootPathRuntime {
        &mut self.path_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_replay_mut_for_test(&mut self) -> &mut FootPathQueue {
        &mut self.path_replay
    }

    pub fn at_frame(frame: u32) -> Self {
        Self {
            neighbor_state: Default::default(),
            path_runtime: FootPathRuntime::at_frame(frame),
            path_replay: Default::default(),
            nav_com: None,
            overflow: crate::util::sparse::Sparse::default(),
            pending_destination_setter: false,
        }
    }

    pub fn nav_com(&self) -> Option<NavTargetRef> {
        self.nav_com
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn nav_com_aux_for_test(&self) -> Option<NavTargetRef> {
        self.nav_com_aux()
    }

    pub fn nav_com_aux(&self) -> Option<NavTargetRef> {
        self.overflow.nav_com_aux
    }

    pub fn suspended_nav_com(&self) -> Option<NavTargetRef> {
        self.overflow.suspended_nav_com
    }

    pub fn publish_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = nav_com;
        self.pending_destination_setter = false;
    }

    pub fn stop_moving(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = None;
    }

    pub fn expire_nav_com(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
        self.nav_com = None;
    }

    pub fn clear_nav_com_aux(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_com_aux = None;
        }
    }

    pub fn set_nav_com_aux(&mut self, target: Option<NavTargetRef>) {
        if target.is_some() || self.overflow.is_stored() {
            self.overflow.nav_com_aux = target;
        }
    }

    pub fn store_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        self.nav_com = nav_com;
    }

    pub fn suspend_nav_com(&mut self) {
        if self.nav_com.is_some() || self.overflow.is_stored() {
            self.overflow.suspended_nav_com = self.nav_com;
        }
    }

    pub fn clear_suspended_nav_com(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.suspended_nav_com = None;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_com_for_test(&mut self, nav_com: Option<NavTargetRef>) {
        self.store_nav_com(nav_com, NameNote::fixture());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_com_aux_for_test(&mut self, nav_com_aux: Option<NavTargetRef>) {
        if nav_com_aux.is_some() || self.overflow.is_stored() {
            self.overflow.nav_com_aux = nav_com_aux;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_suspended_nav_com_for_test(&mut self, suspended_nav_com: Option<NavTargetRef>) {
        NameNote::fixture();
        if suspended_nav_com.is_some() || self.overflow.is_stored() {
            self.overflow.suspended_nav_com = suspended_nav_com;
        }
    }

    pub fn nav_queue(&self) -> &[NavTargetRef] {
        &self.overflow.nav_queue
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_queue_for_test(&mut self, nav_queue: Vec<NavTargetRef>) {
        NameNote::fixture();
        if !nav_queue.is_empty() || self.overflow.is_stored() {
            self.overflow.nav_queue = nav_queue;
        }
    }

    pub fn clear_nav_queue(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_queue.clear();
        }
    }

    pub fn push_nav_queue_front(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_queue.insert(0, target);
    }

    pub fn pop_nav_queue_front(&mut self) -> Option<NavTargetRef> {
        (self.overflow.is_stored() && !self.overflow.nav_queue.is_empty())
            .then(|| self.overflow.nav_queue.remove(0))
    }

    pub fn append_nav_queue(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_queue.push(target);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_nav_queue_for_test(&mut self, target: NavTargetRef) {
        self.append_nav_queue(target, NameNote::fixture());
    }

    pub fn retain_nav_queue(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        if self.overflow.is_stored() {
            self.overflow.nav_queue.retain(keep);
        }
    }

    pub fn nav_list(&self) -> &[NavTargetRef] {
        &self.overflow.nav_list
    }

    pub fn nav_list_loops(&self) -> bool {
        self.overflow.nav_list_loops
    }

    pub fn prepend_nav_list(&mut self, target: NavTargetRef, _: NameNote) {
        self.overflow.nav_list.insert(0, target);
    }

    pub fn queue_nav_list(&mut self, target: NavTargetRef, names_self: bool, _: NameNote) {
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

    pub fn rotate_nav_list(&mut self, head: NavTargetRef, _: NameNote) {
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

    pub fn clear_nav_list(&mut self) {
        if self.overflow.is_stored() {
            self.overflow.nav_list.clear();
        }
    }

    pub fn retain_nav_list(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        if self.overflow.is_stored() {
            self.overflow.nav_list.retain(keep);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_list_for_test(&mut self, nav_list: Vec<NavTargetRef>, loops: bool) {
        NameNote::fixture();
        if !nav_list.is_empty() || loops || self.overflow.is_stored() {
            self.overflow.nav_list = nav_list;
            self.overflow.nav_list_loops = loops;
        }
    }

    pub fn pending_destination_setter(&self) -> bool {
        self.pending_destination_setter
    }

    pub fn owe_destination_setter(&mut self) {
        self.pending_destination_setter = true;
    }

    pub fn settle_destination_setter(&mut self) {
        self.pending_destination_setter = false;
    }

    pub fn destination_setter_owed(&self) -> bool {
        self.pending_destination_setter
    }

    pub fn take_destination_setter(&mut self) -> bool {
        std::mem::take(&mut self.pending_destination_setter)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pending_destination_setter_for_test(&mut self, pending: bool) {
        self.pending_destination_setter = pending;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_threat_coefficient_for_test(&self) -> NativeF64Bits {
        self.path_threat_coefficient()
    }

    pub fn path_threat_coefficient(&self) -> NativeF64Bits {
        self.overflow.threat_avoidance_coefficient
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_threat_coefficient_for_team_for_test(&self, avoids_threats: bool) -> NativeF64Bits {
        self.path_threat_coefficient_for_team(avoids_threats)
    }

    pub fn path_threat_coefficient_for_team(&self, avoids_threats: bool) -> NativeF64Bits {
        if avoids_threats {
            NativeF64Bits::ONE
        } else {
            self.path_threat_coefficient()
        }
    }

    /// Positive zero, which nearly every object keeps, stores nothing.
    pub fn retain_threat_avoidance_after_unlimbo(&mut self, coefficient: NativeF64Bits) {
        if coefficient != default_threat_avoidance_coefficient() || self.overflow.is_stored() {
            self.overflow.threat_avoidance_coefficient = coefficient;
        }
    }
}
