//! State that `slave_manager` owns.

use crate::sim::intern::InternedId;
use crate::sim::miner::miner_state::CargoBale;
use crate::sim::timer::CdTimer;

/// The link to the master, plus the storage of objects without a
/// [`crate::sim::miner::Miner`]. Modded infantry with a miner record
/// keep their cargo in that record. Only a save made before the storage
/// fix can leave surplus ore on the link until the next deposit.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlaveLink {
    owner: Option<u64>,
    cargo: Vec<CargoBale>,
}

impl crate::util::sparse::SparseDefault for SlaveLink {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<SlaveLink> =
            std::sync::LazyLock::new(SlaveLink::default);
        &DEFAULT
    }
}

impl SlaveLink {
    /// SlaveOwner: the master whose manager holds this slave.
    pub fn owner(&self) -> Option<u64> {
        self.owner
    }

    pub fn set_owner(&mut self, owner: Option<u64>) {
        self.owner = owner;
    }

    /// The Storage levels the slave carries, in the order it cut them.
    pub fn cargo(&self) -> &[CargoBale] {
        &self.cargo
    }

    /// [`crate::sim::miner::add_amount`] on this hold: the slave's harvest
    /// and [`crate::sim::world::ObjectSubstrate::add_storage_bales`].
    pub fn add_bales(&mut self, bale: CargoBale, amount: u16) {
        crate::sim::miner::miner_state::add_amount(&mut self.cargo, bale, amount);
    }

    pub fn move_bales_to(&mut self, load: &mut Vec<CargoBale>, room: usize) {
        load.extend(self.cargo.drain(..room.min(self.cargo.len())));
    }

    pub fn take_cargo(&mut self) -> Vec<CargoBale> {
        std::mem::take(&mut self.cargo)
    }

    /// A slave of `master` carrying `cargo`, for fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(master: Option<u64>, cargo: Vec<CargoBale>) -> Self {
        Self {
            owner: master,
            cargo,
        }
    }
}

/// The manager's own state (`SlaveManagerClass+0x5C`, jump table `0x006B0238`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ManagerState {
    /// 0: idle; a building owner moves on once it has built up.
    Ready = 0,
    /// 1: a Slave Miner looks for a field (chain 6).
    Scanning = 1,
    /// 2: driving to the field (chain 6).
    Travelling = 2,
    /// 3: deploying there (chain 6).
    Deploying = 3,
    /// 4: just deployed; the refinery is still building up.
    Deployed = 4,
    /// 5: working; idle slaves go out on every visit.
    Working = 5,
    /// 6: packing up to move (chain 6).
    PackingUp = 6,
}

/// One slave's state (`SlaveControl+4`, jump table `0x006AFD40`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SlaveState {
    /// 0: inside, ready to go out.
    Ready = 0,
    /// 1: looking for ore.
    Scanning = 1,
    /// 2: walking to ore.
    Moving = 2,
    /// 3: digging.
    Harvesting = 3,
    /// 4: carrying its load home.
    Returning = 4,
    /// 5: inside after paying, until `SlaveReloadRate` has passed.
    Reloading = 5,
    /// 6: lost; regrown after `SlaveRegenRate`.
    Dead = 6,
}

/// A `SlaveControl` node (0x14 bytes): the slave, its state and its timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SlaveNode {
    slave: Option<u64>,
    state: SlaveState,
    timer: CdTimer,
}

impl SlaveNode {
    /// The node moves to `state`.
    pub fn enter(&mut self, state: SlaveState) {
        self.state = state;
    }

    /// The node holds `slave`, or none.
    pub fn bind_slave(&mut self, slave: Option<u64>) {
        self.slave = slave;
    }

    /// The node's slave leaves it.
    pub fn take_slave(&mut self) -> Option<u64> {
        self.slave.take()
    }

    /// The node's timer starts at `now` for `frames`.
    pub fn start_timer(&mut self, now: i32, frames: i32) {
        self.timer.start(now, frames);
    }

    /// The node's slave died: it regrows after `regen_rate` frames.
    pub fn die(&mut self, now: i32, regen_rate: i32) {
        self.state = SlaveState::Dead;
        self.timer.start(now, regen_rate);
    }

    /// A fixture's node.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(slave: Option<u64>, state: SlaveState, timer: CdTimer) -> Self {
        Self {
            slave,
            state,
            timer,
        }
    }

    /// See the field.
    pub const fn slave(&self) -> Option<u64> {
        self.slave
    }

    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_slave_for_test(&mut self, slave: Option<u64>) {
        self.slave = slave;
    }

    /// See the field.
    pub const fn state(&self) -> SlaveState {
        self.state
    }

    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: SlaveState) {
        self.state = state;
    }

    /// See the field.
    pub fn timer(&self) -> &CdTimer {
        &self.timer
    }
}

/// `SlaveManagerClass`, held by its master (Techno+0x2D8). Its owner (`+0x24`)
/// is the entity holding it; FreeSlaves takes it off the master, which stands
/// for the owner's release (`0x006B0C67`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SlaveManager {
    /// `+0x28`: the `Enslaves=` type.
    slave_type: InternedId,
    /// `+0x30`: `SlaveRegenRate`.
    regen_rate: i32,
    /// `+0x34`: `SlaveReloadRate`.
    reload_rate: i32,
    /// `+0x38`: the nodes, in the order AI_Update walks them.
    nodes: Vec<SlaveNode>,
    /// `+0x50..+0x58`: every 10 frames.
    ai_timer: CdTimer,
    /// `+0x5C`.
    state: ManagerState,
    /// `+0x60`: the frame stamp the unit-owner states keep.
    frame: i32,
}

impl SlaveManager {
    /// `slave_type`.
    pub fn slave_type(&self) -> InternedId {
        self.slave_type
    }

    /// `reload_rate`.
    pub fn reload_rate(&self) -> i32 {
        self.reload_rate
    }

    /// The manager's AI timer restarts at `now` for `frames`.
    pub fn restart_ai_timer(&mut self, now: i32, frames: i32) {
        self.ai_timer.start(now, frames);
    }

    /// AI_Update stores the node it stepped back at `index`.
    pub fn store_node(&mut self, index: usize, node: SlaveNode) {
        if let Some(slot) = self.nodes.get_mut(index) {
            *slot = node;
        }
    }

    /// The node at `index` scans again.
    pub fn rescan_node(&mut self, index: usize) {
        if let Some(slot) = self.nodes.get_mut(index) {
            slot.state = SlaveState::Scanning;
        }
    }

    /// The last node holding `slave` loses it: it is dead and regrows.
    pub fn bury_slave(&mut self, slave: u64, now: i32) {
        let regen_rate = self.regen_rate;
        if let Some(node) = self
            .nodes
            .iter_mut()
            .rev()
            .find(|node| node.slave == Some(slave))
        {
            node.slave = None;
            node.die(now, regen_rate);
        }
    }

    /// `count` more nodes, each to grow its first slave `regen_rate` frames
    /// after `now`.
    pub fn add_dead_nodes(&mut self, count: usize, now: i32, regen_rate: i32) {
        self.nodes.extend((0..count).map(|_| SlaveNode {
            slave: None,
            state: SlaveState::Dead,
            timer: CdTimer::started(now, regen_rate),
        }));
    }

    /// Take the last node off the manager.
    pub fn pop_node(&mut self) -> Option<SlaveNode> {
        self.nodes.pop()
    }

    /// Every node loses its slave, which `release` frees, and regrows.
    pub fn release_all_slaves(&mut self, now: i32, mut release: impl FnMut(u64)) {
        let regen_rate = self.regen_rate;
        for node in &mut self.nodes {
            if let Some(slave) = node.slave.take() {
                release(slave);
            }
            node.die(now, regen_rate);
        }
    }

    /// The manager enters `state` at `frame`.
    pub fn enter(&mut self, state: ManagerState, frame: i32) {
        self.state = state;
        self.frame = frame;
    }

    /// SlaveManagerClass::Load 0x6B11AC..0x6B11C0 restarts the manager's
    /// AI timer before reading the saved slave records and their timers.
    pub fn restart_timer_after_load(&mut self, frame: i32) {
        self.ai_timer.start(frame, 0);
    }

    /// The constructor (`0x006AF1A0`) at `now`: a node per slave it tried to
    /// create, in state 0 with its timer at `now` for 0, and the AI timer at
    /// `now` for 10. A refused CreateObject still appends its node
    /// (`0x006AF258..0x006AF2C5`), which AI_Update then loses (state 6); the
    /// heap leaves that node's state unwritten, and 0 stands for it.
    pub fn new(
        slave_type: InternedId,
        slaves: impl IntoIterator<Item = Option<u64>>,
        regen_rate: i32,
        reload_rate: i32,
        now: i32,
    ) -> Self {
        Self {
            slave_type,
            regen_rate,
            reload_rate,
            nodes: slaves
                .into_iter()
                .map(|slave| SlaveNode {
                    slave,
                    state: SlaveState::Ready,
                    timer: CdTimer::started(now, 0),
                })
                .collect(),
            ai_timer: CdTimer::started(now, 10),
            state: ManagerState::Ready,
            frame: 0,
        }
    }

    /// `+0x30`: `SlaveRegenRate`.
    pub fn regen_rate(&self) -> i32 {
        self.regen_rate
    }

    pub fn state(&self) -> ManagerState {
        self.state
    }

    pub fn frame(&self) -> i32 {
        self.frame
    }

    pub fn nodes(&self) -> &[SlaveNode] {
        &self.nodes
    }

    pub fn ai_timer(&self) -> CdTimer {
        self.ai_timer
    }

    /// SlaveManagerClass::SuspendWork as Ares inlines it (EnableEMPEffect2
    /// 10062980, the driver change 100458F3..10045953): the AI timer's start
    /// becomes -1 and keeps its duration, a duration of 0 raised to 1.
    pub fn suspend_work(&mut self) {
        let duration = self.ai_timer.duration();
        self.ai_timer = CdTimer::from_raw(-1, if duration == 0 { 1 } else { duration });
    }

    /// SlaveManagerClass::ResumeWork as Ares inlines it (DisableEMPEffect2
    /// 10062650, the driver change): a -1 start becomes `now`.
    pub fn resume_work(&mut self, now: i32) {
        self.ai_timer.resume(now);
    }

    /// The slaves the nodes hold, in node order.
    pub fn slaves(&self) -> impl Iterator<Item = u64> + '_ {
        self.nodes.iter().filter_map(|node| node.slave)
    }

    /// `0x006B09E0`'s membership walk (IsSlaveAtCell), last node first.
    pub fn holds(&self, slave: u64) -> bool {
        self.nodes
            .iter()
            .rev()
            .any(|node| node.slave == Some(slave))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(
        &mut self,
        state: ManagerState,
        frame: i32,
        nodes: Vec<SlaveNode>,
        ai_timer: CdTimer,
    ) {
        self.state = state;
        self.frame = frame;
        self.nodes = nodes;
        self.ai_timer = ai_timer;
    }
}
