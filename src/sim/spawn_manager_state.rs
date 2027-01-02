//! State that `spawn_manager` owns.

use crate::rules::missile_spawn::MissileFamily;
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::timer::CdTimer;
use serde::{Deserialize, Serialize};

/// A spawned child's SpawnOwner, `TechnoClass+0x2D4`: the object whose
/// spawn manager holds the child. The manager's launch sets it
/// (`0x006B7947`); `TechnoClass::PointerExpired` drops it when that owner
/// expires, whatever the control (`0x007077EE..0x007077FD`,
/// [`Self::forget`]). Kill credit and the "do not self-RTB" gate read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SpawnOwner {
    owner: Option<u64>,
}

impl SpawnOwner {
    /// The spawner that launched the object.
    pub fn launched_by(&mut self, owner: u64) {
        self.owner = Some(owner);
    }

    /// The owner's stable id.
    pub const fn owner(self) -> Option<u64> {
        self.owner
    }

    /// PointerExpired's drop of an expiring owner.
    pub fn forget(&mut self) {
        self.owner = None;
    }

    /// Install a fixture's owner.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, owner: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.owner = owner;
    }
}

/// Per-slot state. Native uses 0..7 with no case 5; the gap is preserved by
/// simply not having a variant for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpawnSlotState {
    /// 0 — child sits in limbo on the parent, ready to launch.
    ReadyDocked,
    /// 1 — missile has been sent at the target; the slot waits out
    /// `PauseFrames + TiltFrames` before starting to regenerate.
    KamikazeWait,
    /// 2 — child is out in the world.
    InFlight,
    /// 3 — aircraft child is attacking.
    Attacking,
    /// 4 — aircraft child is coming home to the parent.
    ComingHome,
    /// 6 — child is docked in limbo, reloading.
    Reloading,
    /// 7 — slot has no child; rebuilding one after `SpawnRegenRate` frames.
    Regenerating,
}

/// One pool slot (native `SpawnControl`, 0x18 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpawnSlot {
    /// Stable id of the child, or `None` while regenerating.
    spawn: Option<u64>,
    state: SpawnSlotState,
    /// The slot's timer (`+0x08`): the kamikaze wait, the reload and the
    /// regeneration. A ready slot keeps the timer it last ran out.
    timer: CdTimer,
    /// `+0x14`: set when the pool's child type is one of the three hardcoded
    /// rocket families. Drives the launch's owner gates and the kamikaze path.
    is_missile_spawn: bool,
}

impl SpawnSlot {
    /// A slot entering Regenerating at `frame`, so the world-owned
    /// constructor transaction can fill it.
    pub fn regenerating(frame: i32, is_missile_spawn: bool) -> Self {
        Self {
            spawn: None,
            state: SpawnSlotState::Regenerating,
            timer: CdTimer::started(frame, 0),
            is_missile_spawn,
        }
    }

    /// Phobos `InitialSpawnsNumber`: a slot that starts empty with its
    /// regeneration timer already running (`SpawnTimer.Start(RegenRate)`).
    pub fn deferred_regenerating(frame: i32, regen_rate: u32, is_missile_spawn: bool) -> Self {
        Self {
            spawn: None,
            state: SpawnSlotState::Regenerating,
            timer: CdTimer::started(frame, regen_rate as i32),
            is_missile_spawn,
        }
    }

    /// The child's stable id.
    pub fn spawn(&self) -> Option<u64> {
        self.spawn
    }

    /// The slot's state.
    pub fn state(&self) -> SpawnSlotState {
        self.state
    }

    /// The slot's timer.
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    /// The pool's child is a rocket.
    pub fn is_missile_spawn(&self) -> bool {
        self.is_missile_spawn
    }

    /// A fixture's slot.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        spawn: Option<u64>,
        state: SpawnSlotState,
        timer: CdTimer,
        is_missile_spawn: bool,
    ) -> Self {
        crate::sim::authority_tokens::NameNote::fixture();
        Self {
            spawn,
            state,
            timer,
            is_missile_spawn,
        }
    }

    /// Install a fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: SpawnSlotState) {
        self.state = state;
    }

    /// Install a fixture's child.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spawn_for_test(&mut self, spawn: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.spawn = spawn;
    }

    /// Install a fixture's timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_timer_for_test(&mut self, timer: CdTimer) {
        self.timer = timer;
    }
}

/// Manager-level machine (native `ManagerMode` at +0x70).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpawnManagerMode {
    /// 0 — no target; nothing launches.
    Idle,
    /// 1 — a target is live and slots are being pushed out.
    Launching,
    /// 2 — everything is out; wait for the wing to come home.
    Returning,
}

/// Per-parent spawn pool state (native `SpawnManagerClass`).
#[derive(Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpawnManagerState {
    /// Interned `Spawns=` child type name.
    spawn_type: InternedId,
    /// Which hardcoded rocket family the child belongs to, if any.
    missile_family: Option<MissileFamily>,
    /// `SpawnRegenRate=` in frames.
    regen_rate: u32,
    /// `SpawnReloadRate=` in frames.
    reload_rate: u32,
    /// `PauseFrames + TiltFrames` for this pool's missile family, cached at
    /// construction so the per-tick machine never needs the RuleSet. Zero for
    /// aircraft pools, which never enter `KamikazeWait`.
    kamikaze_wait_frames: u32,
    slots: Vec<SpawnSlot>,
    /// Gates the whole AI pass (20 frames, then 10).
    update_timer: CdTimer,
    /// The manager's SpawnTimer (`+0x5C`): spaces launches across the pool.
    spawn_timer: CdTimer,
    current_target: Option<TargetKind>,
    queued_target: Option<TargetKind>,
    mode: SpawnManagerMode,
}

impl Clone for SpawnManagerState {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let mut slots = std::mem::take(&mut self.slots);
        slots.clone_from(&source.slots);
        *self = Self { slots, ..*source };
    }
}

impl SpawnManagerState {
    /// `missile_family`.
    pub fn missile_family(&self) -> Option<MissileFamily> {
        self.missile_family
    }

    /// A manager of `slots` of `spawn_type`, idle, its first AI pass due
    /// `first_update` frames after `frame`.
    #[allow(clippy::too_many_arguments)]
    pub fn constructed(
        spawn_type: InternedId,
        missile_family: Option<MissileFamily>,
        regen_rate: u32,
        reload_rate: u32,
        kamikaze_wait_frames: u32,
        slots: Vec<SpawnSlot>,
        frame: i32,
        first_update: i32,
    ) -> Self {
        Self {
            spawn_type,
            missile_family,
            regen_rate,
            reload_rate,
            kamikaze_wait_frames,
            slots,
            update_timer: CdTimer::started(frame, first_update),
            spawn_timer: CdTimer::started(frame, 0),
            current_target: None,
            queued_target: None,
            mode: SpawnManagerMode::Idle,
        }
    }

    /// SpawnManagerClass::Load 0x6B7F4A..0x6B7F5A restarts both manager
    /// timers. The subsequent stream reads restore the individual spawn slots.
    pub fn restart_timers_after_load(&mut self, frame: i32) {
        self.update_timer.start(frame, 0);
        self.spawn_timer.start(frame, 0);
    }

    /// Ares capture10045D76..10045D8B resumes the manager's +50 AI gate
    /// only from its -1 start sentinel, preserving the retained duration.
    pub fn resume_update_timer(&mut self, frame: i32) {
        self.update_timer.resume(frame);
    }

    /// Ares EMPulse::updateSpawnManager (10063070) on the manager's two
    /// timers, the SpawnTimer (`+0x5C`) then the UpdateTimer (`+0x50`):
    /// `held` pauses each at its time left (0 at least), otherwise each
    /// resumes from its -1 start.
    pub fn ares_hold_timers(&mut self, held: bool, frame: i32) {
        for timer in [&mut self.spawn_timer, &mut self.update_timer] {
            if held {
                timer.pause(frame);
            } else {
                timer.resume(frame);
            }
        }
    }

    /// The interned `Spawns=` child type.
    pub fn spawn_type(&self) -> InternedId {
        self.spawn_type
    }

    /// `SpawnRegenRate=` in frames.
    pub fn regen_rate(&self) -> u32 {
        self.regen_rate
    }

    /// `SpawnReloadRate=` in frames.
    pub fn reload_rate(&self) -> u32 {
        self.reload_rate
    }

    /// The pool's slots.
    pub fn slots(&self) -> &[SpawnSlot] {
        &self.slots
    }

    /// The AI pass's gate.
    pub fn update_timer(&self) -> CdTimer {
        self.update_timer
    }

    /// The SpawnTimer (`+0x5C`).
    pub fn spawn_timer(&self) -> CdTimer {
        self.spawn_timer
    }

    /// The live target.
    pub fn current_target(&self) -> Option<TargetKind> {
        self.current_target
    }

    /// The target SetTarget queued for the next AI pass.
    pub fn queued_target(&self) -> Option<TargetKind> {
        self.queued_target
    }

    /// The objects whose expiry [`pointer_expired`] acts on besides its
    /// owner's own: the live and queued target and each slot's child. The
    /// pointer-expiry index (`ExpiryListeners`) reaches the owner by these.
    pub fn expiry_names(&self) -> impl Iterator<Item = u64> + '_ {
        [self.current_target, self.queued_target]
            .into_iter()
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                Some(TargetKind::Cell(..)) | None => None,
            })
            .chain(self.slots.iter().filter_map(SpawnSlot::spawn))
    }

    /// Empty slot `index` and start regenerating its child.
    fn regenerate_slot(&mut self, index: usize, frame: i32) {
        let slot = &mut self.slots[index];
        slot.spawn = None;
        slot.state = SpawnSlotState::Regenerating;
        slot.timer = CdTimer::started(frame, self.regen_rate as i32);
    }

    /// Regenerate the slot `child` still fills, if any.
    pub fn release_child(&mut self, child: u64, frame: i32) {
        if let Some(index) = self.slots.iter().position(|slot| slot.spawn == Some(child)) {
            self.regenerate_slot(index, frame);
        }
    }

    /// Empty slot `index`, which regenerates its child, and answer the slot
    /// as it was.
    pub fn vacate_slot(&mut self, index: usize, frame: i32) -> SpawnSlot {
        let slot = self.slots[index];
        self.regenerate_slot(index, frame);
        self.slots[index].is_missile_spawn = false;
        slot
    }

    /// `count` more slots, each to get its first child `regen_rate` frames
    /// after `frame`.
    pub fn add_regenerating_slots(&mut self, count: usize, frame: i32, regen_rate: u32) {
        self.slots.extend((0..count).map(|_| SpawnSlot {
            timer: CdTimer::started(frame, regen_rate as i32),
            ..SpawnSlot::regenerating(frame, false)
        }));
    }

    /// Take the last slot off the pool.
    pub fn pop_slot(&mut self) -> Option<SpawnSlot> {
        self.slots.pop()
    }

    /// The ManagerMode (`+0x70`).
    pub fn mode(&self) -> SpawnManagerMode {
        self.mode
    }

    /// A fixture's idle pool of `slots` with zero rates and timers.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(spawn_type: InternedId, slots: Vec<SpawnSlot>) -> Self {
        crate::sim::authority_tokens::NameNote::fixture();
        Self {
            spawn_type,
            missile_family: None,
            regen_rate: 0,
            reload_rate: 0,
            kamikaze_wait_frames: 0,
            slots,
            update_timer: CdTimer::default(),
            spawn_timer: CdTimer::default(),
            current_target: None,
            queued_target: None,
            mode: SpawnManagerMode::Idle,
        }
    }

    /// Install a fixture's rates.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rates_for_test(&mut self, regen_rate: u32, reload_rate: u32) {
        self.regen_rate = regen_rate;
        self.reload_rate = reload_rate;
    }

    /// Install a fixture's AI gate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_update_timer_for_test(&mut self, update_timer: CdTimer) {
        self.update_timer = update_timer;
    }

    /// Install a fixture's current target.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_target_for_test(&mut self, current_target: Option<TargetKind>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.current_target = current_target;
    }

    /// Install a fixture's queued target.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_queued_target_for_test(&mut self, queued_target: Option<TargetKind>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.queued_target = queued_target;
    }

    /// Install a fixture's mode.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mode_for_test(&mut self, mode: SpawnManagerMode) {
        self.mode = mode;
    }

    /// A fixture's slots.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slots_mut_for_test(&mut self) -> &mut Vec<SpawnSlot> {
        crate::sim::authority_tokens::NameNote::fixture();
        &mut self.slots
    }

    /// Slots whose state is not `Regenerating` — the native
    /// `CountAliveSpawns`. The parent's `Spawner=yes` fire gate uses this.
    pub fn count_alive_spawns(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.state != SpawnSlotState::Regenerating)
            .count()
    }

    /// Slots physically docked on the parent. Native
    /// `SpawnManagerClass::CountDockedSpawns` (`0x006B7D50`) counts only
    /// states 0 (`ReadyDocked`) and 6 (`Reloading`). `NoSpawnAlt` queries this
    /// at draw time; [`Self::count_alive_spawns`] belongs to the fire gate.
    pub fn count_docked_spawns(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| {
                matches!(
                    slot.state,
                    SpawnSlotState::ReadyDocked | SpawnSlotState::Reloading
                )
            })
            .count()
    }

    /// Phobos `SpawnManagerClass::CountLaunchingSpawns`: children that are
    /// alive but not docked, i.e. the complement of
    /// [`Self::count_docked_spawns`] inside [`Self::count_alive_spawns`].
    pub fn count_launching_spawns(&self) -> usize {
        self.count_alive_spawns() - self.count_docked_spawns()
    }

    /// Native `0x006B7D80`, read by the Drive/Ship Process_Movement gate
    /// (0x4B272C / 0x6A1D49) before its no-queue path request: slots waiting
    /// out a kamikaze launch (state 1), plus in-flight children (state 2)
    /// outside limbo (+81) whose own type sets `MissileSpawn=` (+D68).
    /// `in_flight_missile` answers for an in-flight child.
    pub fn count_launched_missiles(&self, in_flight_missile: impl Fn(u64) -> bool) -> usize {
        self.slots
            .iter()
            .filter(|slot| match slot.state {
                SpawnSlotState::KamikazeWait => true,
                SpawnSlotState::InFlight => slot.spawn.is_some_and(&in_flight_missile),
                _ => false,
            })
            .count()
    }

    /// `SpawnManagerClass::SetTarget` (`0x006B7B90`): a target that differs
    /// from the live one is queued, never written straight through. The next AI
    /// pass promotes it.
    pub fn queue_target(
        &mut self,
        target: Option<TargetKind>,
        _: crate::sim::authority_tokens::NameNote,
    ) {
        if target != self.current_target {
            self.queued_target = target;
        }
    }

    /// [`Self::queue_target`] for a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target(&mut self, target: Option<TargetKind>) {
        self.queue_target(target, crate::sim::authority_tokens::NameNote::fixture());
    }

    /// Promote the queued target, as every state branch does before reading
    /// `current_target`: `if (NewTarget) { Target = NewTarget; NewTarget = 0; }`.
    pub fn promote_queued_target(&mut self) -> Option<TargetKind> {
        if self.queued_target.is_some() {
            self.current_target = self.queued_target.take();
        }
        self.current_target
    }
}

/// Frames between AI passes once the manager has run (`0x006B7260`).
pub const UPDATE_PERIOD_FRAMES: i32 = 10;
/// The manager's SpawnTimer after a launch when the *owner* type does not set
/// `MissileSpawn=` (`0x006B73B9`). No stock YR parent sets it.
pub const LAUNCH_DELAY_FRAMES: i32 = 20;
/// The SpawnTimer when the owner type sets `MissileSpawn=yes` (`0x006B73A8`).
pub const LAUNCH_DELAY_FRAMES_MISSILE_PARENT: i32 = 9;
/// Height difference (leptons) under which a returning child counts as docked
/// (`0x006B77FA`).
pub const DOCK_HEIGHT_EPSILON_LEPTONS: i32 = 0x14;
/// Adjacent-cell direction of the cell a launched aircraft holds (`0x006B75F0`).
pub const ADJACENT_DIR_ON_LAUNCH: u8 = 0;
/// Adjacent-cell direction a waiting aircraft holds (`0x006B76BE`). Phobos
/// (hook `0x006B769F`) keeps it at the launch's cell
/// ([`SpawnHost::holds_at_launch_cell`]).
pub const ADJACENT_DIR_WHILE_HELD: u8 = 4;

/// Where the manager sends a child (`Assign_Destination(dest, 1)`, vt+0x480).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnDestination {
    /// The manager's target, or NULL.
    Target(Option<TargetKind>),
    /// `Map[owner GetMapCoords]->Adjacent_Cell(direction)` (`0x00481810`).
    Adjacent(u8),
    /// The owner itself.
    Owner,
}

/// The manager a body works on, which every host reaches.
pub trait SpawnPool {
    /// The manager, fetched afresh on every call.
    fn manager(&mut self) -> &mut SpawnManagerState;
    /// The manager for a read, which leaves the owner untouched: the per-frame
    /// UpdateTimer gate and every PointerExpired broadcast read it first.
    fn manager_ref(&self) -> &SpawnManagerState;
}

/// What PointerExpired's arms ([`pointer_expired_arms`]) read besides the
/// manager they write. Queries do not change the world.
pub trait SpawnQuery: SpawnPool {
    /// The frame counter (`0x00A8ED84`).
    fn frame(&self) -> i32;
    fn is_owner(&self, id: u64) -> bool;
    /// The child's Health (`+0x6C`).
    fn child_health(&self, child: u64) -> i32;
    /// The child is on the kamikaze tracker (`+0x6CA`).
    fn child_tracked(&self, child: u64) -> bool;
}

/// What a slot's fill ([`fill_slot`]), case 7's and the constructor's
/// (`0x006B6C90`), reaches besides the manager.
pub trait SpawnFill: SpawnPool {
    /// The pool's nodes are missiles: its type is one of the three Rules
    /// families (`0x006B78F8..0x006B790E`), or in an Ares game a
    /// `Missile.Custom` type (SpawnManagerClass_Update_CustomMissile
    /// 100613A0).
    fn pool_is_spawn_missile(&self) -> bool;
    /// Case 7's `CreateObject(owner's house)` (type vt+0x8C). `spawn_type` is
    /// the type selected for this slot (`Spawner` queue or the pool default).
    fn create_child(&mut self, spawn_type: InternedId) -> Option<u64>;
    /// The child type the constructor uses for initial slot `index`
    /// (Phobos `Spawns.Queue[index]`, else the pool default).
    fn initial_child_spawn_type(&mut self, _index: usize) -> InternedId {
        self.manager_ref().spawn_type()
    }
    /// The child type a regenerating slot creates now. Phobos
    /// `SpawnManagerClass_Update_Spawns`: the first `Spawns.Queue` entry whose
    /// current child count is short, else the pool default.
    fn fill_child_spawn_type(&mut self, _index: usize) -> InternedId {
        self.manager_ref().spawn_type()
    }
    /// `Limbo` (vt+0xD4, `FootClass::Limbo`).
    fn limbo(&mut self, child: u64);
    /// The child's SpawnOwner (`+0x2D4`) set to the owner (`0x006B7947`).
    fn adopt(&mut self, child: u64);
}

/// What the manager's bodies reach outside the manager: its owner, its
/// children and the kamikaze tracker. Queries do not change the world.
/// It supplies the reads of the `SpawnManagerClass` bodies: AI (`0x006B7230`),
/// PointerExpired (`0x006B7C60`), ClearAllTargets (`0x006B7BB0`) and
/// Kill_All_Spawns (`0x006B7100`). The constructor's fill needs only
/// [`SpawnFill`] of it, and PointerExpired's arms only [`SpawnQuery`].
pub trait SpawnHost: SpawnQuery + SpawnFill {
    /// The pool's type is Rules' `CMislType=` (`0x006B74BC`, `0x006B7513`).
    fn pool_is_cmisl(&self) -> bool;
    /// Phobos `SpawnManagerClass_AI_InitDestination` plays: aircraft wait for
    /// the rest of the wing at the cell their launch gave them.
    fn holds_at_launch_cell(&self) -> bool;
    /// The owner's locomotor Is_Moving (ILocomotion `+0x10`, `0x006B731E`).
    fn owner_is_moving(&mut self) -> bool;
    /// The owner's locomotor Is_Moving_Now (ILocomotion `+0x80`, `0x006B7349`).
    fn owner_is_moving_now(&mut self) -> bool;
    /// A Foot owner's locomotor-swap latch (`+0x6AD`, `0x006B737C`).
    fn owner_locomotor_swap(&self) -> bool;
    /// The owner type's `MissileSpawn=` (`+0xD68`, `0x006B7392`).
    fn owner_missile_spawn(&self) -> bool;
    /// `Burst=` of the owner's GetWeapon(0) (vt+0x3F8), `None` without a
    /// WeaponType (`0x006B73DC..0x006B73E2`).
    fn owner_weapon_burst(&self) -> Option<i32>;
    /// The owner's Health (`+0x6C`).
    fn owner_health(&self) -> i32;
    /// The owner's IsAlive (`+0x90`).
    fn owner_is_alive(&self) -> bool;
    /// The owner's GetMapCoords (vt+0x1B8).
    fn owner_cell(&self) -> (i32, i32);
    /// The owner's CanFireAtTarget (vt+0x3AC, `0x006B7B43`).
    fn can_fire_at(&mut self, target: TargetKind) -> bool;
    /// The child's Ammo (`+0x2FC`).
    fn child_ammo(&self, child: u64) -> i32;
    /// The child type's `MissileSpawn=` (`+0x6C4 -> +0xD68`).
    fn child_missile_spawn(&self, child: u64) -> bool;
    /// The child's GetMapCoords (vt+0x1B8).
    fn child_cell(&self, child: u64) -> (i32, i32);
    /// The child's Location Z less the owner's (`+0xA4`, `0x006B77F7`).
    fn child_height_over_owner(&self, child: u64) -> i32;
    /// Case 0's launch (`0x006B73FC..0x006B7505`): GetFLH with the owner's
    /// CurrentBurstIndex (`+0x3B8`), which a burst launch sets to the slot's
    /// parity first, then the child's Unlimbo (vt+0xD8) at that coordinate
    /// facing the owner.
    fn launch(&mut self, child: u64, burst_parity: Option<i32>);
    /// The owner's CurrentBurstIndex back to 0 after a burst launch
    /// (`0x006B757A..0x006B7585`).
    fn reset_owner_burst(&mut self);
    /// A `CMislType=` pool's `V3TAKOFF` at the launched child (`0x006B751B..`).
    fn takeoff_anim(&mut self, child: u64);
    fn set_destination(&mut self, child: u64, destination: SpawnDestination);
    /// `Queue_Mission(mission, 0)` (vt+0x1E8).
    fn queue_mission(&mut self, child: u64, mission: MissionType);
    /// `Queue_Mission(mission, true)` — the launch hook's immediate Attack.
    fn queue_mission_now(&mut self, child: u64, mission: MissionType) {
        self.queue_mission(child, mission);
    }
    /// `Assign_Target` (vt+0x3C8).
    fn assign_target(&mut self, child: u64, target: Option<TargetKind>);
    /// Phobos `Spawner.AttackImmediately` hook 0x6B7600 clears the launched
    /// child's Aircraft `+0x6D5` `IsReturningFromAttackRun` byte.
    fn clear_returning_from_attack_run(&mut self, _child: u64) {}
    /// Case 6's rearm: Ammo from the type's `Ammo=`, Health and the estimate
    /// from its `Strength=` (`0x006B788F..0x006B78AA`).
    fn refill(&mut self, child: u64);
    /// `UnInit` (vt+0xF8).
    fn uninit(&mut self, child: u64);
    /// The kamikaze tracker's Push (`0x0054E3B0`).
    fn push(&mut self, child: u64, target: Option<TargetKind>);
    /// The callers' `{Frame, 2}` restart of the tracker's timer (`0x00ABC5F8`).
    fn restart_kamikaze(&mut self);
    /// The kamikaze tracker's Remove (`0x0054E590`).
    fn kamikaze_remove(&mut self, child: u64);
    /// Phobos `Spawner.DelayFrames=` override for the AI update timer and the
    /// post-launch SpawnTimer; `None` keeps the native 20/10 and 20/9.
    fn spawner_delay_frames_override(&self) -> Option<i32> {
        None
    }
    /// Phobos `Spawner.AttackImmediately`: a freshly launched aircraft gets
    /// the target and Attack mission immediately instead of the hold cell.
    fn attack_immediately(&self) -> bool {
        false
    }
    /// Whether the child has reached the owner's recycle point (Phobos
    /// `Spawner.RecycleRange`/`RecycleCoord` replace the native cell/height
    /// test while on).
    fn should_recycle(&self, child: u64) -> bool {
        self.child_cell(child) == self.owner_cell()
            && self.child_height_over_owner(child) < DOCK_HEIGHT_EPSILON_LEPTONS
    }
    /// Phobos's recycle hook: play `Spawner.RecycleAnim` at the child and
    /// move the child to the owner before the docking Limbo.
    fn prepare_recycle(&mut self, _child: u64) {}
    /// Phobos `Promote.IncludeSpawns`: raise each child's veterancy to the
    /// owner's.
    fn promote_spawns(&mut self) {}
}

/// `SpawnManagerClass::AI @ 0x006B7230`.
pub fn ai(host: &mut impl SpawnHost) {
    let frame = host.frame();
    if !host.manager_ref().update_timer.expired(frame) {
        return;
    }
    let update_period = if host.manager_ref().mode == SpawnManagerMode::Launching
        && host.manager_ref().count_docked_spawns() != 0
    {
        host.spawner_delay_frames_override()
            .map_or(UPDATE_PERIOD_FRAMES, |delay| {
                delay.min(UPDATE_PERIOD_FRAMES)
            })
    } else {
        UPDATE_PERIOD_FRAMES
    };
    host.manager().update_timer = CdTimer::started(frame, update_period);
    let mut index = 0;
    while index < host.manager_ref().slots.len() {
        // Phobos `Promote.IncludeSpawns` hook `0x6B7282` sits at the head of
        // the per-slot loop (`0x6B7964 jl 0x6B727F`), so a child launched by
        // an earlier slot in this same AI pass is promoted by the next
        // iteration.
        host.promote_spawns();
        visit_slot(host, index, frame);
        index += 1;
    }
    manager_status(host, frame);
}

/// The per-node switch (jump table `0x006B7B6C`).
pub fn visit_slot(host: &mut impl SpawnHost, index: usize, frame: i32) {
    use SpawnSlotState::*;
    // The slot as the visit read it: the arms below write the live slot
    // through `host`, and their callbacks (launch, recall, pointer expiry)
    // write it too.
    let slot = host.manager_ref().slots[index];
    let Some(child) = slot.spawn else {
        // Only a regenerating node is without a unit.
        if slot.state == Regenerating && slot.timer.expired(frame) {
            fill_slot(host, index);
        }
        return;
    };
    match slot.state {
        ReadyDocked => launch_slot(host, index, child, frame),
        KamikazeWait => {
            if slot.timer.expired(frame) {
                pointer_expired(host, child);
            }
        }
        InFlight => {
            if slot.is_missile_spawn {
                return;
            }
            match host.manager().promote_queued_target() {
                None => {
                    recall(host, child);
                    host.manager().slots[index].state = ComingHome;
                }
                Some(target) => {
                    if host.attack_immediately() {
                        // Hook 0x6B7600 clears AircraftClass's
                        // IsReturningFromAttackRun byte (+0x6D5) before the
                        // target and immediate Attack order.
                        host.clear_returning_from_attack_run(child);
                        host.assign_target(child, Some(target));
                        host.queue_mission_now(child, MissionType::Attack);
                    } else {
                        let direction = if host.holds_at_launch_cell() {
                            ADJACENT_DIR_ON_LAUNCH
                        } else {
                            ADJACENT_DIR_WHILE_HELD
                        };
                        host.set_destination(child, SpawnDestination::Adjacent(direction));
                        host.queue_mission(child, MissionType::Move);
                    }
                }
            }
        }
        Attacking => {
            let target = host.manager().promote_queued_target();
            match target.filter(|_| host.child_ammo(child) != 0) {
                Some(target) => {
                    host.assign_target(child, Some(target));
                    host.queue_mission(child, MissionType::Attack);
                }
                None => {
                    recall(host, child);
                    host.manager().slots[index].state = ComingHome;
                }
            }
        }
        ComingHome => {
            let target = host.manager().promote_queued_target();
            match target.filter(|_| host.child_ammo(child) >= 1) {
                Some(target) => {
                    host.manager().slots[index].state = Attacking;
                    host.assign_target(child, Some(target));
                    host.queue_mission(child, MissionType::Attack);
                }
                None if host.should_recycle(child) => {
                    host.prepare_recycle(child);
                    host.limbo(child);
                    let manager = host.manager();
                    let reload = manager.reload_rate as i32;
                    let slot = &mut manager.slots[index];
                    slot.state = Reloading;
                    slot.timer = CdTimer::started(frame, reload);
                }
                None => recall(host, child),
            }
        }
        Reloading => {
            if slot.timer.expired(frame) {
                host.manager().slots[index].state = ReadyDocked;
                host.refill(child);
            }
        }
        Regenerating => {
            if slot.timer.expired(frame) {
                fill_slot(host, index);
            }
        }
    }
}

/// Case 0 (`0x006B72A2..0x006B760E`): with a target, the SpawnTimer run out
/// and the manager not Returning, the child launches.
pub fn launch_slot(host: &mut impl SpawnHost, index: usize, child: u64, frame: i32) {
    let manager = host.manager_ref();
    let missile = manager.slots[index].is_missile_spawn;
    if manager.current_target.is_none()
        || !manager.spawn_timer.expired(frame)
        || manager.mode == SpawnManagerMode::Returning
    {
        return;
    }
    // HouseClass::IonSensitivesShouldBeOffline (`0x0053A130`) answers false.
    // The owner's locomotor queries (`0x006B72FE..0x006B7357`): a Building
    // owner has none and answers false, the arm Ares'
    // SpawnManagerClass_Update_Buildings (Ares.dll 10061350, hook 0x6B72F9)
    // skips to instead of gamemd's E_POINTER.
    if missile && (host.owner_is_moving() || host.owner_is_moving_now()) {
        return;
    }
    if host.owner_locomotor_swap() {
        return;
    }
    let delay = host
        .spawner_delay_frames_override()
        .unwrap_or(if host.owner_missile_spawn() {
            LAUNCH_DELAY_FRAMES_MISSILE_PARENT
        } else {
            LAUNCH_DELAY_FRAMES
        });
    host.manager().spawn_timer = CdTimer::started(frame, delay);
    let parity = (missile && host.owner_weapon_burst().is_some_and(|burst| burst > 1))
        .then_some((index & 1) as i32);
    host.manager().slots[index].state = SpawnSlotState::InFlight;
    host.launch(child, parity);
    if host.pool_is_cmisl() {
        host.takeoff_anim(child);
    }
    if parity.is_some() {
        host.reset_owner_burst();
    }
    if host.manager_ref().slots[index].is_missile_spawn {
        let target = host.manager().promote_queued_target();
        host.set_destination(child, SpawnDestination::Target(target));
        host.queue_mission(child, MissionType::Move);
    } else {
        // Hook `0x6B7600` runs after the stock destination setup and skips
        // only the stock `QueueMission(Move, false)` when AttackImmediately
        // is on, so the launch-cell destination is still assigned.
        host.set_destination(child, SpawnDestination::Adjacent(ADJACENT_DIR_ON_LAUNCH));
        if host.attack_immediately() {
            // Hook `0x6B7600` clears the launched Aircraft's `+0x6D5`
            // IsReturningFromAttackRun byte before its target and order.
            host.clear_returning_from_attack_run(child);
            let target = host.manager_ref().current_target;
            host.assign_target(child, target);
            host.queue_mission_now(child, MissionType::Attack);
        } else {
            host.queue_mission(child, MissionType::Move);
        }
    }
}

/// Case 7's body (`0x006B78D3..0x006B7953`), also the constructor's
/// (`0x006B6D3C..0x006B6DA1`): a new child in limbo, flagged by the pool type,
/// with the owner as its SpawnOwner.
pub fn fill_slot(host: &mut impl SpawnFill, index: usize) {
    let spawn_type = host.fill_child_spawn_type(index);
    fill_slot_with_spawn_type(host, index, spawn_type);
}

/// Case 7's creation half with an explicit child type (Phobos constructor
/// `Spawns.Queue[index]` or the pool default).
pub fn fill_slot_with_spawn_type(host: &mut impl SpawnFill, index: usize, spawn_type: InternedId) {
    // RESIDUAL: case 7 assumes CreateObject succeeds and the constructor
    // leaves out a node whose CreateObject fails (`0x006B6D5A`); a VERA
    // construction that fails leaves the slot regenerating for the next pass.
    // Trigger: a `Spawns=` type VERA cannot construct (none in retail).
    let Some(child) = host.create_child(spawn_type) else {
        return;
    };
    // `0x006B78F5..0x006B792C`: the node's IsSpawnMissile comes from the
    // manager's SpawnType (`[esi+0x28]`), not the slot's queued child type.
    let missile = host.pool_is_spawn_missile();
    let slot = &mut host.manager().slots[index];
    slot.spawn = Some(child);
    slot.is_missile_spawn = missile;
    host.limbo(child);
    host.adopt(child);
    host.manager().slots[index].state = SpawnSlotState::ReadyDocked;
}

/// `Assign_Destination(owner, 1)`, `Assign_Target(NULL)` and
/// `Queue_Mission(Move, 0)` (`0x006B7663..0x006B7687`, `0x006B7838..`).
pub fn recall(host: &mut impl SpawnHost, child: u64) {
    host.set_destination(child, SpawnDestination::Owner);
    host.assign_target(child, None);
    host.queue_mission(child, MissionType::Move);
}

/// The manager status after the node walk (`0x006B796A..`).
pub fn manager_status(host: &mut impl SpawnHost, frame: i32) {
    use SpawnSlotState::*;
    match host.manager_ref().mode {
        SpawnManagerMode::Idle => {
            let Some(target) = host.manager().promote_queued_target() else {
                return;
            };
            if !host.can_fire_at(target) {
                clear_all_targets(host);
                return;
            }
            host.manager().mode = SpawnManagerMode::Launching;
        }
        SpawnManagerMode::Launching => {
            let manager = host.manager_ref();
            if manager.current_target.is_none() {
                clear_all_targets(host);
                return;
            }
            if !manager
                .slots
                .iter()
                .all(|slot| matches!(slot.state, InFlight | Regenerating))
            {
                return;
            }
            let mut pushed = false;
            let mut index = 0;
            while index < host.manager_ref().slots.len() {
                // Read before the host's calls below rewrite this slot.
                let slot = host.manager_ref().slots[index];
                index += 1;
                let Some(child) = slot.spawn.filter(|_| slot.state == InFlight) else {
                    continue;
                };
                let target = host.manager_ref().current_target;
                if !host.child_missile_spawn(child) {
                    host.manager().slots[index - 1].state = Attacking;
                    host.assign_target(child, target);
                    host.queue_mission(child, MissionType::Attack);
                    continue;
                }
                pushed = true;
                host.push(child, target);
                host.restart_kamikaze();
                let manager = host.manager();
                if manager.slots[index - 1].is_missile_spawn {
                    let wait = manager.kamikaze_wait_frames as i32;
                    let slot = &mut manager.slots[index - 1];
                    slot.state = KamikazeWait;
                    slot.timer = CdTimer::started(frame, wait);
                } else {
                    pointer_expired(host, child);
                }
            }
            if pushed {
                clear_all_targets(host);
            }
            host.manager().mode = SpawnManagerMode::Returning;
        }
        SpawnManagerMode::Returning => {
            let manager = host.manager();
            if !manager
                .slots
                .iter()
                .any(|slot| matches!(slot.state, Attacking | ComingHome))
            {
                manager.mode = SpawnManagerMode::Idle;
            }
        }
    }
}

/// `SpawnManagerClass::PointerExpired @ 0x006B7C60`, an else-if chain:
///
/// ```text
/// if      (expired == Target)    { Target = 0; if (!NewTarget) ClearAllTargets(); }
/// else if (expired == NewTarget) { NewTarget = 0; }
/// else if (expired is a slot's unit, walked from the last slot)
///         { unless the unit has Health, is off the tracker and the slot is
///           not a missile slot: Unit = 0, state 7, timer {Frame, RegenRate} }
/// else if (expired == Owner)     { Kill_All_Spawns(); ClearAllTargets(); }
/// ```
///
/// The target arm is the only thing in the engine that drops a destroyed
/// target: SetTarget queues, and the promote never promotes NULL.
///
/// The slot guard (`0x006B7CDD..0x006B7CF2`) exists because Limbo broadcasts
/// (`0x005F4D61`): a docking Hornet's Limbo would otherwise expire its own
/// slot and strand it in limbo.
///
/// Every id compared here but the owner's is named by
/// [`SpawnManagerState::expiry_names`].
///
/// The target arm's ClearAllTargets and the owner arm's pair are each that
/// arm's last act. This answers that tail instead of making it, and the
/// caller runs it on the same manager: [`pointer_expired`] for the manager's
/// own bodies and the oracle, the broadcast after `notify_pointer_expired`.
#[must_use = "run the tail: kill_all_spawns for KillAllSpawns, then clear_all_targets"]
pub fn pointer_expired_arms(host: &mut impl SpawnQuery, expired: u64) -> Option<SpawnExpiryTail> {
    let frame = host.frame();
    let expired_target = Some(TargetKind::Entity(expired));
    let manager = host.manager_ref();
    if manager.current_target == expired_target {
        let manager = host.manager();
        manager.current_target = None;
        return manager
            .queued_target
            .is_none()
            .then_some(SpawnExpiryTail::ClearAllTargets);
    }
    if manager.queued_target == expired_target {
        host.manager().queued_target = None;
        return None;
    }
    if let Some(index) = manager
        .slots
        .iter()
        .rposition(|slot| slot.spawn == Some(expired))
    {
        let missile = manager.slots[index].is_missile_spawn;
        if host.child_health(expired) > 0 && !host.child_tracked(expired) && !missile {
            return None;
        }
        host.manager().regenerate_slot(index, frame);
        return None;
    }
    host.is_owner(expired)
        .then_some(SpawnExpiryTail::KillAllSpawns)
}

/// What a PointerExpired arm leaves its caller to run last
/// ([`pointer_expired_arms`]), on the world host: Kill_All_Spawns UnInits and
/// Pushes children, ClearAllTargets Pushes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnExpiryTail {
    /// The target arm with no queued target: `ClearAllTargets()`.
    ClearAllTargets,
    /// The owner arm: `Kill_All_Spawns(); ClearAllTargets();`.
    KillAllSpawns,
}

/// `SpawnManagerClass::PointerExpired @ 0x006B7C60` whole on one host:
/// [`pointer_expired_arms`], then the tail it answers. The manager's own
/// bodies call it (KamikazeWait, the Launching pass, ClearAllTargets) and the
/// oracle replays it; the broadcast's forward runs the tail itself
/// (`notify_pointer_expired`).
pub fn pointer_expired(host: &mut impl SpawnHost, expired: u64) {
    if let Some(tail) = pointer_expired_arms(host, expired) {
        if tail == SpawnExpiryTail::KillAllSpawns {
            kill_all_spawns(host);
        }
        clear_all_targets(host);
    }
}

/// `SpawnManagerClass::ClearAllTargets @ 0x006B7BB0`: each slot in state 2
/// whose child's type sets `MissileSpawn=` goes to the kamikaze tracker with
/// the target (NULL when PointerExpired's target arm just dropped it, so the
/// missile takes the cell ahead of its facing), the tracker restarts for 2
/// frames and PointerExpired frees the slot; then the status and both
/// targets clear.
///
/// A Dreadnought or Boomer slot is still in state 2 while the manager waits
/// out the inter-launch delay, so a target that dies then frees the slot at
/// once and its missile flies on under the tracker.
pub fn clear_all_targets(host: &mut impl SpawnHost) {
    let mut index = 0;
    while index < host.manager_ref().slots.len() {
        // Read before the host's calls below rewrite this slot.
        let slot = host.manager_ref().slots[index];
        index += 1;
        let Some(child) = slot
            .spawn
            .filter(|_| slot.state == SpawnSlotState::InFlight)
        else {
            continue;
        };
        if !host.child_missile_spawn(child) {
            continue;
        }
        let target = host.manager_ref().current_target;
        host.push(child, target);
        host.restart_kamikaze();
        if let Some(child) = host.manager_ref().slots[index - 1].spawn {
            pointer_expired(host, child);
        }
    }
    let manager = host.manager();
    manager.mode = SpawnManagerMode::Idle;
    manager.queued_target = None;
    manager.current_target = None;
}

/// `SpawnManagerClass::Kill_All_Spawns @ 0x006B7100`: from the last slot,
/// every slot not regenerating becomes state 7 with no child and the timer
/// `{Frame, duration}`, where the duration is 0 for a live owner (Health and
/// IsAlive) and `SpawnRegenRate` otherwise. Before that:
///
/// - **Docked or reloading** (0, 6): the child UnInits.
/// - **KamikazeWait** (1): the missile leaves the tracker (Remove) and
///   UnInits — the salvo dies with its launcher.
/// - **Out** (2, 3, 4): the kamikaze tracker's Push with the target, without
///   the restart; Push crashes a child whose type is not `MissileSpawn=`
///   (a sunk Carrier's Hornets fall like shot-down aircraft).
///
/// It never touches the targets; the PointerExpired owner arm pairs it with
/// ClearAllTargets.
pub fn kill_all_spawns(host: &mut impl SpawnHost) {
    use SpawnSlotState::*;
    let frame = host.frame();
    let duration = if host.owner_health() > 0 && host.owner_is_alive() {
        0
    } else {
        host.manager_ref().regen_rate as i32
    };
    for index in (0..host.manager_ref().slots.len()).rev() {
        // Read before the arms below rewrite this slot.
        let slot = host.manager_ref().slots[index];
        match (slot.state, slot.spawn) {
            (Regenerating, _) => continue,
            (ReadyDocked | Reloading, child) => {
                host.manager().slots[index].state = Regenerating;
                if let Some(child) = child {
                    host.uninit(child);
                }
            }
            (KamikazeWait, child) => {
                if let Some(child) = child {
                    host.kamikaze_remove(child);
                }
                host.manager().slots[index].state = Regenerating;
                if let Some(child) = child {
                    host.uninit(child);
                }
            }
            (InFlight | Attacking | ComingHome, child) => {
                host.manager().slots[index].state = Regenerating;
                let target = host.manager_ref().current_target;
                if let Some(child) = child {
                    host.push(child, target);
                }
            }
        }
        let slot = &mut host.manager().slots[index];
        slot.spawn = None;
        slot.timer = CdTimer::started(frame, duration);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SpawnManagerState {
    /// Install a fixture's spawn timer.
    pub fn set_spawn_timer_for_test(&mut self, timer: CdTimer) {
        self.spawn_timer = timer;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SpawnManagerState {
    /// A fixture's manager, every field as given.
    #[allow(clippy::too_many_arguments)]
    pub fn with_all_for_test(
        spawn_type: InternedId,
        missile_family: Option<MissileFamily>,
        regen_rate: u32,
        reload_rate: u32,
        kamikaze_wait_frames: u32,
        slots: Vec<SpawnSlot>,
        update_timer: CdTimer,
        spawn_timer: CdTimer,
        current_target: Option<TargetKind>,
        queued_target: Option<TargetKind>,
        mode: SpawnManagerMode,
    ) -> Self {
        Self {
            spawn_type,
            missile_family,
            regen_rate,
            reload_rate,
            kamikaze_wait_frames,
            slots,
            update_timer,
            spawn_timer,
            current_target,
            queued_target,
            mode,
        }
    }
}
