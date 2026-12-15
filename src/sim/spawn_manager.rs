//! `SpawnManagerClass` — the sub-unit pool carried by V3 Launcher,
//! Dreadnought, Boomer, Aircraft Carrier and Destroyer.
//!
//! A techno whose type sets `Spawns=` owns a fixed pool of children. Each slot
//! holds one child plus a small state machine; the manager itself has a second,
//! three-state machine that decides when the wing launches and when it comes
//! home. The manager issues only high-level orders (unlimbo, target, mission,
//! limbo) — flight, firing and death belong to the children's own systems.
//!
//! The parent never fires a real bullet at the target: its `Spawner=yes` weapon
//! short-circuits in the fire path and only hands the target to this manager
//! (`SpawnManagerClass::SetTarget`). Without this module those units carry a
//! `Damage=1` rangefinder weapon and nothing else, which is why a V3 Launcher
//! or Dreadnought is combat-inert until the manager exists.
//!
//! ## The original's bodies
//!
//! `SpawnManagerClass::AI @ 0x006B7230`, `PointerExpired @ 0x006B7C60`,
//! `ClearAllTargets @ 0x006B7BB0` and `Kill_All_Spawns @ 0x006B7100` are
//! ported whole over a [`SpawnHost`]: the manager's own fields and the order
//! of every call the original makes on its owner, its children and the
//! kamikaze tracker. Like the original, which re-reads `this` after each
//! call, the bodies fetch the manager from the host on every access, so a
//! PointerExpired broadcast that a call sets off (a child's Limbo or UnInit)
//! acts on the same state.
//!
//! - AI runs from its owner's `TechnoClass::AI` (`0x006FA94C..0x006FA958`,
//!   `if (+0x2D0) vt+0x5C()`), after the mission dispatch, the passive scan,
//!   the bomb, the SlaveManager and CaptureManager, the IsAlive gate
//!   (`0x006FA735`) and the cloak (`vt+0x410`, `0x006FA946`): see
//!   `world::techno_ai`. A Unit's own Fire_At_Target (`0x007365E1`) follows
//!   its `FootClass::AI` (`0x0073647B`), so the target a V3 hands its manager
//!   when it fires waits for the next AI pass.
//! - AI self-gates on an update timer: 20 frames from construction, 10
//!   thereafter. All slot work and the manager status run only then.
//! - `CountAliveSpawns` (`0x006B7D30`) counts every slot whose state is not
//!   `Regenerating`. The parent's fire gate uses it.
//! - The manager makes **two** separate missile tests. The per-slot
//!   `IsMissileSpawn` flag (`SpawnControl+0x14`) compares the pool's type
//!   against `[General] V3RocketType/DMislType/CMislType` (see
//!   `rules::missile_spawn`); the Launching pass and ClearAllTargets read the
//!   **child type's own `MissileSpawn=`** (`+0xD68`). They coincide in stock
//!   YR; both are kept because a mod can separate them.
//!
//! The constructor's slot fill needs only [`SpawnFill`] of the host, and
//! PointerExpired's arms only [`SpawnQuery`]. The constructor transaction
//! ([`commit_spawn_manager_pool`]) and the broadcast's forward
//! ([`notify_pointer_expired`]) run them on hosts that reach no more; the
//! broadcast then runs the arm's tail (Kill_All_Spawns, ClearAllTargets).
//!
//! Native comparison: `tools/rocket_oracle/spawn_manager.py` runs the five
//! bodies (with SetTarget `0x006B7B90`) over scripted V3, Dreadnought, Boomer
//! and Carrier pools; `spawn_manager_oracle_tests` replays every step through
//! these bodies and compares the call log and the manager, its nodes, the
//! kamikaze timer, the owner's burst index and the children after each step.
//! The launch coordinate is `tools/projectile_oracle/ifv_fire_coord.json`'s
//! (`launch_coordinate`).
//!
//! ## `Spawned=`
//!
//! `Spawned=` (`TechnoTypeClass+0xD54`, `ObjectType::spawned`) has four
//! verified readers — `search_instructions operand_pattern=0xd54]` finds
//! `AircraftClass::Is_Cell_Free_For_Landing` (two sites),
//! `TechnoClass::GetFireError` (`0x006FC67B`, T36 in `combat::fire_error`),
//! `TechnoClass::Set_ArchiveTarget` and `TechnoClass::IsIdleForAutoTarget`.
//! Only GetFireError's is ported; the other three are not this slice's.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/world, sim/combat, sim/movement, rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::BTreeMap;

use crate::sim::world::FrameEffects;
use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::missile_spawn::MissileFamily;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::combat::TargetKind;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::kamikaze::KamikazeTracker;
use crate::sim::mission::MissionType;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::world::PlanningState;
use crate::sim::world::construct_resolved_object_limbo_at_height;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    ObjectSubstrate, PlacementEvidence, RevealRequest, Simulation, UninitContext,
};
use crate::util::direction::DIRECTION_DELTAS;

#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_oracle_tests.rs"]
mod oracle_tests;
#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_tests.rs"]
mod tests;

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
    /// The owner's stable id.
    pub(crate) const fn owner(self) -> Option<u64> {
        self.owner
    }

    /// PointerExpired's drop of an expiring owner.
    pub(crate) fn forget(&mut self) {
        self.owner = None;
    }

    /// Install a fixture's owner.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, owner: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.owner = owner;
    }
}

/// Frames the manager waits before its very first AI pass
/// (`UpdateTimer.Duration = 0x14` at construction).
const FIRST_UPDATE_DELAY_FRAMES: i32 = 20;
/// Frames between AI passes once the manager has run (`0x006B7260`).
const UPDATE_PERIOD_FRAMES: i32 = 10;
/// The manager's SpawnTimer after a launch when the *owner* type does not set
/// `MissileSpawn=` (`0x006B73B9`). No stock YR parent sets it.
const LAUNCH_DELAY_FRAMES: i32 = 20;
/// The SpawnTimer when the owner type sets `MissileSpawn=yes` (`0x006B73A8`).
const LAUNCH_DELAY_FRAMES_MISSILE_PARENT: i32 = 9;
/// Height difference (leptons) under which a returning child counts as docked
/// (`0x006B77FA`).
const DOCK_HEIGHT_EPSILON_LEPTONS: i32 = 0x14;
/// Leptons a launch adds to its GetFLH Z (`ADD EAX,0xa` at `0x006B74B2`).
const LAUNCH_Z_LIFT_LEPTONS: i32 = 10;
/// X and Y a `CMislType=` launch takes off its GetFLH coordinate: the dwords
/// at `0x0084009C` and `0x008400A0` (`0x006B74C4`, `0x006B74CA`), 40 and 40 in
/// the retail bytes. Those two reads are their only references.
const CMISL_LAUNCH_OFFSET_LEPTONS: [i32; 2] = [40, 40];
/// Adjacent-cell direction of the cell a launched aircraft holds (`0x006B75F0`).
const ADJACENT_DIR_ON_LAUNCH: u8 = 0;
/// Adjacent-cell direction a waiting aircraft holds (`0x006B76BE`).
const ADJACENT_DIR_WHILE_HELD: u8 = 4;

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
        crate::sim::game_entity::NameNote::fixture();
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
    pub(crate) fn set_spawn_for_test(&mut self, spawn: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.spawn = spawn;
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

// `clone_from` keeps the target's slot buffer: an AI pass restarts the update
// timer, so the entity cache copy (`SpawnManagerStore::update`,
// `ObjectSubstrate::sync_spawn_manager_cache`) runs every 10 frames per pool.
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

/// World-owned parent spawn pools. The entity's manager box is a derived
/// read/save cache; this table is the only gameplay writer.
#[derive(Debug, Clone, Default)]
pub struct SpawnManagerStore {
    records: BTreeMap<u64, SpawnManagerState>,
}

impl SpawnManagerStore {
    pub(crate) fn records(&self) -> &BTreeMap<u64, SpawnManagerState> {
        &self.records
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, SpawnManagerState>) {
        self.records = records;
    }

    pub(crate) fn get(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.records.get(&owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, owner: u64, manager: SpawnManagerState) {
        self.records.insert(owner, manager);
    }

    pub(crate) fn update<T>(
        &mut self,
        entities: &mut crate::sim::entity_store::EntityStore,
        owner: u64,
        mut update: impl FnMut(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        let record = self.records.get_mut(&owner)?;
        let result = update(record);
        if entities
            .get(owner)
            .and_then(|entity| entity.spawn_manager())
            == Some(&*record)
        {
            return Some(result);
        }
        if let Some(cached) = entities
            .get_mut(owner)
            .and_then(|entity| entity.spawn_manager_mut())
        {
            cached.clone_from(record);
        } else if let Some(entity) = entities.get_mut(owner) {
            entity.install_spawn_manager(Box::new(record.clone()));
        }
        Some(result)
    }

    pub(crate) fn import_cache(
        &mut self,
        entity: &crate::sim::game_entity::GameEntity,
        owner: u64,
    ) {
        if let Some(manager) = entity.spawn_manager().cloned() {
            self.records.insert(owner, manager);
        }
    }

    fn remove(&mut self, entities: &mut crate::sim::entity_store::EntityStore, owner: u64) {
        self.records.remove(&owner);
        if let Some(entity) = entities.get_mut(owner) {
            entity.clear_spawn_manager();
        }
    }
}

impl ObjectSubstrate {
    pub(crate) fn spawn_manager(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.spawn_managers.get(owner).or_else(|| {
            self.entities
                .get(owner)
                .and_then(|entity| entity.spawn_manager())
        })
    }

    pub(crate) fn update_spawn_manager<T>(
        &mut self,
        owner: u64,
        update: impl FnMut(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        if self.spawn_managers.get(owner).is_none() {
            self.import_spawn_manager_cache(owner);
        }
        self.spawn_managers
            .update(&mut self.entities, owner, update)
    }

    pub(crate) fn clear_spawn_manager_target(&mut self, owner: u64) {
        let Some(note) = self
            .entities
            .get_mut(owner)
            .map(|entity| entity.note_names())
        else {
            return;
        };
        self.update_spawn_manager(owner, |manager| manager.queue_target(None, note));
    }

    pub(crate) fn import_spawn_manager_cache(&mut self, owner: u64) {
        if let Some(entity) = self.entities.get(owner) {
            self.spawn_managers.import_cache(entity, owner);
        }
    }

    /// Whether `owner` carries a manager, whose table record a spawn host
    /// then reads and writes ([`Self::opened_spawn_manager`]); a table that
    /// lacks the record imports the entity's cache first.
    fn open_spawn_manager(&mut self, owner: u64) -> bool {
        if self.spawn_managers.get(owner).is_none() {
            if self.spawn_manager(owner).is_none() {
                return false;
            }
            self.import_spawn_manager_cache(owner);
        }
        true
    }

    /// The record a spawn host opened ([`Self::open_spawn_manager`]) for a
    /// read, which leaves the owner untouched.
    fn opened_spawn_manager(&self, owner: u64) -> &SpawnManagerState {
        self.spawn_managers
            .records
            .get(&owner)
            .expect("a spawn manager keeps its owner for the call")
    }

    /// The record a spawn host opened for a write. A slot's child and the
    /// targets are names the pointer-expiry index reads, so the owner's names
    /// are noted first.
    fn opened_spawn_manager_mut(&mut self, owner: u64) -> &mut SpawnManagerState {
        if let Some(entity) = self.entities.get_mut(owner) {
            let _ = entity.note_names();
        }
        self.spawn_managers
            .records
            .get_mut(&owner)
            .expect("a spawn manager keeps its owner for the call")
    }

    pub(crate) fn sync_spawn_manager_cache(&mut self, owner: u64) {
        let Some(manager) = self.spawn_managers.get(owner) else {
            return;
        };
        if self
            .entities
            .get(owner)
            .and_then(|entity| entity.spawn_manager())
            == Some(manager)
        {
            return;
        }
        if let Some(cached) = self
            .entities
            .get_mut(owner)
            .and_then(|entity| entity.spawn_manager_mut())
        {
            cached.clone_from(manager);
        } else if let Some(entity) = self.entities.get_mut(owner) {
            entity.install_spawn_manager(Box::new(manager.clone()));
        }
    }

    pub(crate) fn remove_spawn_manager(&mut self, owner: u64) {
        self.spawn_managers.remove(&mut self.entities, owner);
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_spawn_managers(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.spawn_manager(),
                self.spawn_managers.get(id),
                "spawn manager cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.spawn_managers.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.spawn_manager().is_some())
                .count(),
            "spawn manager table contains a missing owner"
        );
    }
}

impl SpawnManagerState {
    /// SpawnManagerClass::Load 0x6B7F4A..0x6B7F5A restarts both manager
    /// timers. The subsequent stream reads restore the individual spawn slots.
    pub(crate) fn restart_timers_after_load(&mut self, frame: i32) {
        self.update_timer.start(frame, 0);
        self.spawn_timer.start(frame, 0);
    }

    /// Ares capture10045D76..10045D8B resumes the manager's +50 AI gate
    /// only from its -1 start sentinel, preserving the retained duration.
    pub(crate) fn resume_update_timer(&mut self, frame: i32) {
        self.update_timer.resume(frame);
    }

    /// Ares EMPulse::updateSpawnManager (10063070) on the manager's two
    /// timers, the SpawnTimer (`+0x5C`) then the UpdateTimer (`+0x50`):
    /// `held` pauses each at its time left (0 at least), otherwise each
    /// resumes from its -1 start.
    pub(crate) fn ares_hold_timers(&mut self, held: bool, frame: i32) {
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
    pub(crate) fn expiry_names(&self) -> impl Iterator<Item = u64> + '_ {
        [self.current_target, self.queued_target]
            .into_iter()
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                Some(TargetKind::Cell(..)) | None => None,
            })
            .chain(self.slots.iter().filter_map(SpawnSlot::spawn))
    }

    /// The ManagerMode (`+0x70`).
    pub fn mode(&self) -> SpawnManagerMode {
        self.mode
    }

    /// A fixture's idle pool of `slots` with zero rates and timers.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(spawn_type: InternedId, slots: Vec<SpawnSlot>) -> Self {
        crate::sim::game_entity::NameNote::fixture();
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
    pub(crate) fn set_current_target_for_test(&mut self, current_target: Option<TargetKind>) {
        crate::sim::game_entity::NameNote::fixture();
        self.current_target = current_target;
    }

    /// Install a fixture's queued target.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_queued_target_for_test(&mut self, queued_target: Option<TargetKind>) {
        crate::sim::game_entity::NameNote::fixture();
        self.queued_target = queued_target;
    }

    /// Install a fixture's mode.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_mode_for_test(&mut self, mode: SpawnManagerMode) {
        self.mode = mode;
    }

    /// A fixture's slots.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slots_mut_for_test(&mut self) -> &mut Vec<SpawnSlot> {
        crate::sim::game_entity::NameNote::fixture();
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
    pub(crate) fn count_launched_missiles(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
        rules: &RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> usize {
        self.slots
            .iter()
            .filter(|slot| match slot.state {
                SpawnSlotState::KamikazeWait => true,
                SpawnSlotState::InFlight => slot
                    .spawn
                    .and_then(|id| entities.get_with_status(id))
                    .filter(|(_, status)| !status.in_limbo())
                    .and_then(|(child, _)| interner.object_type(child.type_ref(), rules))
                    .is_some_and(|kind| kind.missile_spawn),
                _ => false,
            })
            .count()
    }

    /// `SpawnManagerClass::SetTarget` (`0x006B7B90`): a target that differs
    /// from the live one is queued, never written straight through. The next AI
    /// pass promotes it.
    pub(crate) fn queue_target(
        &mut self,
        target: Option<TargetKind>,
        _: crate::sim::game_entity::NameNote,
    ) {
        if target != self.current_target {
            self.queued_target = target;
        }
    }

    /// [`Self::queue_target`] for a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target(&mut self, target: Option<TargetKind>) {
        self.queue_target(target, crate::sim::game_entity::NameNote::fixture());
    }

    /// Promote the queued target, as every state branch does before reading
    /// `current_target`: `if (NewTarget) { Target = NewTarget; NewTarget = 0; }`.
    fn promote_queued_target(&mut self) -> Option<TargetKind> {
        if self.queued_target.is_some() {
            self.current_target = self.queued_target.take();
        }
        self.current_target
    }
}

/// Build the manager state for a freshly constructed parent.
///
/// Mirrors `TechnoClass::Init_Managers` (`0x006F3FF4`): the manager exists iff
/// the type's `Spawns=` resolves to a real object type. The slot vector is
/// created here; the world-owned constructor transaction materialises every
/// child before the parent attempts Unlimbo. The constructor
/// (`0x006B6C90`) writes every node timer and the SpawnTimer as
/// `{Frame, 0}` and the UpdateTimer as `{Frame, 20}`. Boxed as the entity
/// keeps it (`GameEntity::spawn_manager`).
pub fn init_spawn_manager(
    obj: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    frame: u32,
) -> Option<Box<SpawnManagerState>> {
    let spawn_type_name = obj.spawns.as_deref()?;
    if obj.spawns_number <= 0 {
        return None;
    }
    // TechnoType ReadINI714E9E resolves Spawns through AircraftType67BD30; an unresolved
    // name leaves the pointer null and no manager is created.
    rules.object_in_category(
        crate::rules::object_type::ObjectCategory::Aircraft,
        spawn_type_name,
    )?;

    let missile_family = rules.missile_spawn.family_of(spawn_type_name);
    // The node flag and the post-launch wait: the three Rules families, and
    // in an Ares game a `Missile.Custom` type ([`RuleSet::spawn_missile_wait_frames`]).
    let kamikaze_wait_frames = rules.spawn_missile_wait_frames(spawn_type_name);
    let is_missile_spawn = kamikaze_wait_frames.is_some();
    let frame = frame as i32;
    let slots = (0..obj.spawns_number.max(0) as usize)
        .map(|_| SpawnSlot {
            spawn: None,
            // Slots enter Regenerating so the world-owned constructor
            // transaction can fill them (`commit_spawn_manager_pool`). Native
            // fills them in the manager constructor.
            state: SpawnSlotState::Regenerating,
            timer: CdTimer::started(frame, 0),
            is_missile_spawn,
        })
        .collect();

    Some(Box::new(SpawnManagerState {
        spawn_type: interner.intern(spawn_type_name),
        missile_family,
        regen_rate: obj.spawn_regen_rate,
        reload_rate: obj.spawn_reload_rate,
        kamikaze_wait_frames: kamikaze_wait_frames.unwrap_or(0),
        slots,
        update_timer: CdTimer::started(frame, FIRST_UPDATE_DELAY_FRAMES),
        spawn_timer: CdTimer::started(frame, 0),
        current_target: None,
        queued_target: None,
        mode: SpawnManagerMode::Idle,
    }))
}

// ---------------------------------------------------------------------------
// The original's bodies
// ---------------------------------------------------------------------------

/// Where the manager sends a child (`Assign_Destination(dest, 1)`, vt+0x480).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpawnDestination {
    /// The manager's target, or NULL.
    Target(Option<TargetKind>),
    /// `Map[owner GetMapCoords]->Adjacent_Cell(direction)` (`0x00481810`).
    Adjacent(u8),
    /// The owner itself.
    Owner,
}

/// The manager a body works on, which every host reaches.
trait SpawnPool {
    /// The manager, fetched afresh on every call.
    fn manager(&mut self) -> &mut SpawnManagerState;
    /// The manager for a read, which leaves the owner untouched: the per-frame
    /// UpdateTimer gate and every PointerExpired broadcast read it first.
    fn manager_ref(&self) -> &SpawnManagerState;
}

/// What PointerExpired's arms ([`pointer_expired_arms`]) read besides the
/// manager they write. Queries do not change the world.
trait SpawnQuery: SpawnPool {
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
trait SpawnFill: SpawnPool {
    /// The pool's nodes are missiles: its type is one of the three Rules
    /// families (`0x006B78F8..0x006B790E`), or in an Ares game a
    /// `Missile.Custom` type (SpawnManagerClass_Update_CustomMissile
    /// 100613A0).
    fn pool_is_spawn_missile(&self) -> bool;
    /// Case 7's `CreateObject(owner's house)` (type vt+0x8C).
    fn create_child(&mut self) -> Option<u64>;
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
trait SpawnHost: SpawnQuery + SpawnFill {
    /// The pool's type is Rules' `CMislType=` (`0x006B74BC`, `0x006B7513`).
    fn pool_is_cmisl(&self) -> bool;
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
    /// `Assign_Target` (vt+0x3C8).
    fn assign_target(&mut self, child: u64, target: Option<TargetKind>);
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
}

/// `SpawnManagerClass::AI @ 0x006B7230`.
fn ai(host: &mut impl SpawnHost) {
    let frame = host.frame();
    if !host.manager_ref().update_timer.expired(frame) {
        return;
    }
    host.manager().update_timer = CdTimer::started(frame, UPDATE_PERIOD_FRAMES);
    let mut index = 0;
    while index < host.manager_ref().slots.len() {
        visit_slot(host, index, frame);
        index += 1;
    }
    manager_status(host, frame);
}

/// The per-node switch (jump table `0x006B7B6C`).
fn visit_slot(host: &mut impl SpawnHost, index: usize, frame: i32) {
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
                Some(_) => {
                    host.set_destination(
                        child,
                        SpawnDestination::Adjacent(ADJACENT_DIR_WHILE_HELD),
                    );
                    host.queue_mission(child, MissionType::Move);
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
                None if host.child_cell(child) == host.owner_cell()
                    && host.child_height_over_owner(child) < DOCK_HEIGHT_EPSILON_LEPTONS =>
                {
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
fn launch_slot(host: &mut impl SpawnHost, index: usize, child: u64, frame: i32) {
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
    let delay = if host.owner_missile_spawn() {
        LAUNCH_DELAY_FRAMES_MISSILE_PARENT
    } else {
        LAUNCH_DELAY_FRAMES
    };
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
    } else {
        host.set_destination(child, SpawnDestination::Adjacent(ADJACENT_DIR_ON_LAUNCH));
    }
    host.queue_mission(child, MissionType::Move);
}

/// Case 7's body (`0x006B78D3..0x006B7953`), also the constructor's
/// (`0x006B6D3C..0x006B6DA1`): a new child in limbo, flagged by the pool type,
/// with the owner as its SpawnOwner.
fn fill_slot(host: &mut impl SpawnFill, index: usize) {
    // RESIDUAL: case 7 assumes CreateObject succeeds and the constructor
    // leaves out a node whose CreateObject fails (`0x006B6D5A`); a VERA
    // construction that fails leaves the slot regenerating for the next pass.
    // Trigger: a `Spawns=` type VERA cannot construct (none in retail).
    let Some(child) = host.create_child() else {
        return;
    };
    // `0x006B78F8..0x006B792C`: the node's IsSpawnMissile from the pool type.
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
fn recall(host: &mut impl SpawnHost, child: u64) {
    host.set_destination(child, SpawnDestination::Owner);
    host.assign_target(child, None);
    host.queue_mission(child, MissionType::Move);
}

/// The manager status after the node walk (`0x006B796A..`).
fn manager_status(host: &mut impl SpawnHost, frame: i32) {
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
/// own bodies and the oracle, the broadcast after [`notify_pointer_expired`].
#[must_use = "run the tail: kill_all_spawns for KillAllSpawns, then clear_all_targets"]
fn pointer_expired_arms(host: &mut impl SpawnQuery, expired: u64) -> Option<SpawnExpiryTail> {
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
        let manager = host.manager();
        let regen = manager.regen_rate as i32;
        let slot = &mut manager.slots[index];
        slot.spawn = None;
        slot.state = SpawnSlotState::Regenerating;
        slot.timer = CdTimer::started(frame, regen);
        return None;
    }
    host.is_owner(expired)
        .then_some(SpawnExpiryTail::KillAllSpawns)
}

/// What a PointerExpired arm leaves its caller to run last
/// ([`pointer_expired_arms`]), on the world host: Kill_All_Spawns UnInits and
/// Pushes children, ClearAllTargets Pushes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpawnExpiryTail {
    /// The target arm with no queued target: `ClearAllTargets()`.
    ClearAllTargets,
    /// The owner arm: `Kill_All_Spawns(); ClearAllTargets();`.
    KillAllSpawns,
}

/// `SpawnManagerClass::PointerExpired @ 0x006B7C60` whole on one host:
/// [`pointer_expired_arms`], then the tail it answers. The manager's own
/// bodies call it (KamikazeWait, the Launching pass, ClearAllTargets) and the
/// oracle replays it; the broadcast's forward runs the tail itself
/// ([`notify_pointer_expired`]).
fn pointer_expired(host: &mut impl SpawnHost, expired: u64) {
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
fn clear_all_targets(host: &mut impl SpawnHost) {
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
fn kill_all_spawns(host: &mut impl SpawnHost) {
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
// ---------------------------------------------------------------------------

/// Phobos `BuildingExt::ApplyPoweredKillSpawns` (`src/Ext/Building/Body.cpp:293`),
/// called at the start of `BuildingClass::Update` (`0x0043FBEF`): a powered
/// spawner whose owner is offline resets its manager and destroys every
/// aircraft child still attacking or returning. `ResetTarget` is the native
/// `SpawnManagerClass::ClearAllTargets` (`0x006B7BB0`) and is shared with the
/// other callers.
pub(crate) fn phobos_powered_kill_spawns(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !rules.phobos() {
        return;
    }
    let applies = match sim.substrate.entities.get(owner_id) {
        Some(entity) if entity.category() == EntityCategory::Structure => {
            let Some(object) = sim.interner.object_type(entity.type_ref(), rules) else {
                return;
            };
            object.phobos_powered_kill_spawns
                && sim.building_operational_state(owner_id, rules) == Some(false)
        }
        _ => false,
    };
    if !applies {
        return;
    }
    if let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        host.apply_powered_kill_spawns();
        host.sync_cache();
    }
}

/// `TechnoClass::AI`'s SpawnManager call (`0x006FA94C..0x006FA958`) for one
/// owner: `SpawnManagerClass::AI`.
pub(crate) fn spawn_manager_ai(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        ai(&mut host);
        host.sync_cache();
    }
}

/// Materialise every empty slot of a freshly constructed parent.
///
/// Native `SpawnManagerClass`'s constructor creates the whole pool up front
/// (CreateObject, Limbo and the SpawnOwner per slot) so `CountAliveSpawns`
/// is already full when the parent's first placement or fire attempt runs.
/// Its host ([`PoolSpawn`]) reaches the parent's manager, its children and
/// the constructor transaction each child goes through, nothing else.
pub(crate) fn commit_spawn_manager_pool(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    session: &crate::sim::scenario_session::ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &mut Houses,
    planning: &mut PlanningState,
    owner_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(mut host) = PoolSpawn::new(
        substrate,
        interner,
        session,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        houses,
        planning,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) else {
        return;
    };
    for index in 0..host.manager_ref().slots.len() {
        if host.manager_ref().slots[index].spawn.is_none() {
            fill_slot(&mut host, index);
        }
    }
    host.sync_cache();
}

/// [`pointer_expired_arms`] for one listening manager, from
/// `TechnoClass::PointerExpired`'s forward (`0x00707B19..0x00707B24`), which
/// sits outside the control test, so a cloak's `Detach_All(0)` reaches it as
/// a Destroy or UnInit does.
///
/// Every object joins the expiry roster in `ObjectClass::Constructor @
/// 0x005F3900` (append `0x005F3A85..0x005F3A8B`) and the announce loop
/// (`0x00725947..0x0072595F`) does not skip the announcer, so a spawner's own
/// expiry reaches the owner arm at its roster slot: at its Destroy and its
/// UnInit, a live spawner's Limbo (`0x005F4D61`) and each cloak broadcast. A
/// live owner's docked children UnInit and its slots regenerate at once
/// (`Kill_All_Spawns`); the next AI pass rebuilds them.
///
/// It answers the arm's tail, which the broadcast runs right after: for
/// [`SpawnExpiryTail::KillAllSpawns`] [`kill_all_spawns_with_context`], then
/// for either [`clear_all_spawn_targets`], each with
/// `UninitContext::new(rules)` and the caller's frame effects. The tail's
/// hosts sync the entity cache, so this syncs it only when no tail follows,
/// as the original's one sync came after the tail.
#[must_use = "run the tail: kill_all_spawns_with_context for KillAllSpawns, then \
              clear_all_spawn_targets"]
pub(crate) fn notify_pointer_expired(
    substrate: &mut ObjectSubstrate,
    kamikaze: &KamikazeTracker,
    binary_frame: u32,
    listener_id: u64,
    expired_id: u64,
) -> Option<SpawnExpiryTail> {
    let mut host = ExpirySpawn::new(substrate, kamikaze, binary_frame, listener_id)?;
    let tail = pointer_expired_arms(&mut host, expired_id);
    if tail.is_none() {
        host.sync_cache();
    }
    tail
}

/// [`clear_all_targets`] for one owner. Native callers besides the manager's
/// own bodies: the Stop event (`0x004C7634`), Stun (`0x006FCD90`, wired for
/// its death arm), Retaliate_And_Scan's CANT arm (`0x007098FB`) and
/// UnitClass::Fire_At_Target's CANT case (`0x0073705E`). The pointer-expiry
/// broadcast also runs it as PointerExpired's tail ([`notify_pointer_expired`]).
pub(crate) fn clear_all_spawn_targets(
    sim: &mut Simulation,
    owner_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        clear_all_targets(&mut host);
        host.sync_cache();
    }
}

/// [`kill_all_spawns`] for one owner. Native callers, and which are wired:
/// - `SpawnManagerClass::PointerExpired(owner)` — WIRED: every broadcast of
///   the owner's own expiry reaches it at the owner's roster slot, where
///   [`notify_pointer_expired`] answers [`SpawnExpiryTail::KillAllSpawns`]
///   and the broadcast runs it.
/// - `TechnoClass::ChangeOwner` (`0x0070157E`) — WIRED, via
///   `Simulation::change_owner`; this is the mind-control path.
/// - `TemporalClass::InitiateWarp` (`0x0071AF39`) — WIRED, via
///   `sim::temporal`: a chrono-warped spawner loses its pool first.
/// - `TechnoClass::ImbueLocomotor` (`0x00710021`), the Magnetron lift —
///   WIRED, via `Simulation::imbue_locomotor`.
/// - `TechnoClass::Stun` (`0x006FCD40`) — WIRED via
///   `Simulation::stun`, which a lifted Foot skips.
pub(crate) fn kill_all_spawns_with_context(
    sim: &mut Simulation,
    owner_id: u64,
    context: UninitContext<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(sim, owner_id, context) {
        kill_all_spawns(&mut host);
        host.sync_cache();
    }
}

/// The world behind [`SpawnHost`]: the owner's manager and its children.
struct WorldSpawn<'a, 'c> {
    sim: &'a mut Simulation,
    owner_id: u64,
    context: UninitContext<'c>,
}

impl<'a, 'c> WorldSpawn<'a, 'c> {
    /// A host for an owner that carries a manager
    /// ([`ObjectSubstrate::open_spawn_manager`]).
    fn new(sim: &'a mut Simulation, owner_id: u64, context: UninitContext<'c>) -> Option<Self> {
        if !sim.substrate.open_spawn_manager(owner_id) {
            return None;
        }
        Some(Self {
            sim,
            owner_id,
            context,
        })
    }

    fn sync_cache(&mut self) {
        self.sim.substrate.sync_spawn_manager_cache(self.owner_id);
    }

    /// The body of Phobos' `ApplyPoweredKillSpawns` after its offline test:
    /// `ResetTarget`, then the `Attacking`/`Returning` children receive their
    /// own Health through `C4Warhead` with ignored defenses and no passenger
    /// escape.
    fn apply_powered_kill_spawns(&mut self) {
        clear_all_targets(self);
        let children: Vec<u64> = self
            .manager_ref()
            .slots
            .iter()
            .filter(|slot| {
                matches!(
                    slot.state,
                    SpawnSlotState::Attacking | SpawnSlotState::ComingHome
                )
            })
            .filter_map(|slot| slot.spawn)
            .collect();
        for child in children {
            self.destroy_spawn_child(child);
        }
    }

    fn destroy_spawn_child(&mut self, child: u64) {
        let rules = self.context.rules();
        let registry = self.context.registry();
        let Some(health) = self
            .sim
            .substrate
            .entities
            .health(child)
            .map(|health| health.current())
        else {
            return;
        };
        let warhead = self.sim.interner.intern(&rules.bridge_warheads.c4_name);
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            child,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        self.sim
            .commit_direct_damage_receiver(rules, registry, event, self.context.effects());
    }

    fn child_type(&self, child: u64) -> Option<&crate::rules::object_type::ObjectType> {
        let rules = self.context.rules();
        let entity = self.sim.substrate.entities.get(child)?;
        self.sim.object_type(entity.type_ref(), rules)
    }

    fn owner_type(&self) -> Option<&crate::rules::object_type::ObjectType> {
        let rules = self.context.rules();
        let owner = self.sim.substrate.entities.get(self.owner_id)?;
        self.sim.object_type(owner.type_ref(), rules)
    }
}

impl SpawnPool for WorldSpawn<'_, '_> {
    fn manager(&mut self) -> &mut SpawnManagerState {
        self.sim.substrate.opened_spawn_manager_mut(self.owner_id)
    }

    fn manager_ref(&self) -> &SpawnManagerState {
        self.sim.substrate.opened_spawn_manager(self.owner_id)
    }
}

impl SpawnQuery for WorldSpawn<'_, '_> {
    fn frame(&self) -> i32 {
        self.sim.session.binary_frame() as i32
    }

    fn is_owner(&self, id: u64) -> bool {
        id == self.owner_id
    }

    fn child_health(&self, child: u64) -> i32 {
        object_health(&self.sim.substrate.entities, child)
    }

    fn child_tracked(&self, child: u64) -> bool {
        self.sim.kamikaze.contains(child)
    }
}

impl SpawnFill for WorldSpawn<'_, '_> {
    fn pool_is_spawn_missile(&self) -> bool {
        spawn_missile_pool(
            &self.sim.interner,
            self.context.rules(),
            self.manager_ref().spawn_type,
        )
    }

    fn create_child(&mut self) -> Option<u64> {
        let rules = self.context.rules();
        let order = ChildOrder::of(
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.session,
            rules,
            self.owner_id,
        )?;
        self.sim.construct_resolved_object_limbo_at_height(
            order.object,
            order.house,
            order.rx,
            order.ry,
            order.facing,
            order.z,
            rules,
            self.context.effects(),
        )
    }

    fn limbo(&mut self, child: u64) {
        if !limbo_is_noop(&self.sim.substrate.entities, child) {
            self.sim
                .techno_limbo_with_context(child, self.context.reborrow());
        }
    }

    fn adopt(&mut self, child: u64) {
        adopt_spawn(&mut self.sim.substrate.entities, child, self.owner_id);
    }
}

impl SpawnHost for WorldSpawn<'_, '_> {
    fn pool_is_cmisl(&self) -> bool {
        let rules = self.context.rules();
        cmisl_pool(&self.sim.interner, rules, self.manager_ref().spawn_type)
    }

    fn owner_is_moving(&mut self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| crate::sim::movement::motion_query::is_moving(owner) == Some(true))
    }

    fn owner_is_moving_now(&mut self) -> bool {
        let rules = self.context.rules();
        let sim = &*self.sim;
        sim.substrate
            .entities
            .get(self.owner_id)
            .zip(sim.substrate.entities.body_facing(self.owner_id))
            .is_some_and(|(owner, body_facing)| {
                crate::sim::movement::motion_query::is_moving_now(
                    owner,
                    body_facing,
                    crate::sim::movement::SpeedRules::new(rules, &sim.interner, &sim.houses),
                    sim.session.binary_frame(),
                )
            })
    }

    fn owner_locomotor_swap(&self) -> bool {
        // SpawnManager6B737C reads Foot+6AD, the locomotor-swap latch,
        // independent of Unit deployment6E0..6E2.
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| owner.lift().swap_active())
    }

    fn owner_missile_spawn(&self) -> bool {
        self.owner_type().is_some_and(|kind| kind.missile_spawn)
    }

    fn owner_weapon_burst(&self) -> Option<i32> {
        let rules = self.context.rules();
        let owner = self.sim.substrate.entities.get(self.owner_id)?;
        crate::sim::combat::combat_weapon::primary_for_tier(
            self.owner_type()?,
            owner.veterancy.rank(),
        )
        .and_then(|id| rules.weapon(id))
        .map(|weapon| weapon.burst)
    }

    fn owner_health(&self) -> i32 {
        object_health(&self.sim.substrate.entities, self.owner_id)
    }

    fn owner_is_alive(&self) -> bool {
        self.sim
            .substrate
            .entities
            .status(self.owner_id)
            .is_some_and(|status| status.is_object_alive() && !status.is_dying())
    }

    fn owner_cell(&self) -> (i32, i32) {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .map_or((-1, -1), |owner| {
                (
                    i32::from(owner.position.rx()),
                    i32::from(owner.position.ry()),
                )
            })
    }

    fn can_fire_at(&mut self, target: TargetKind) -> bool {
        // Unit's vt+0x3AC is `TechnoClass::CanFireAtTarget @ 0x006F7780`
        // (InRange with the selected weapon).
        let rules = self.context.rules();
        let Some(terrain) = self.sim.map.resolved_terrain.as_ref() else {
            return false;
        };
        let sim = &*self.sim;
        crate::sim::combat::can_fire_at_target(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            &sim.interner,
            self.owner_id,
            &target,
            terrain,
            Some(&sim.house_alliances),
            &crate::sim::combat::line_of_fire::LineOfFireInputs {
                overlay_grid: sim.map.overlay_grid.as_ref(),
                overlay_registry: self.context.registry(),
                alliances: Some(&sim.house_alliances),
                buildings: Some(crate::sim::combat::line_of_fire::CellBuildings::of(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                )),
            },
        )
    }

    fn child_ammo(&self, child: u64) -> i32 {
        self.sim
            .substrate
            .entities
            .get(child)
            .and_then(|c| c.ammo())
            .map(|a| a.current())
            // Real Aircraft retain their signed count, including -1. This
            // fallback applies only to incomplete/non-Aircraft data.
            .unwrap_or(i32::MAX)
    }

    fn child_missile_spawn(&self, child: u64) -> bool {
        self.child_type(child)
            .is_some_and(|kind| kind.missile_spawn)
    }

    fn child_cell(&self, child: u64) -> (i32, i32) {
        self.sim
            .substrate
            .entities
            .get(child)
            .map_or((-2, -2), |child| {
                (
                    i32::from(child.position.rx()),
                    i32::from(child.position.ry()),
                )
            })
    }

    fn child_height_over_owner(&self, child: u64) -> i32 {
        let terrain = self.sim.map.resolved_terrain.as_ref();
        let location_z = |id| {
            self.sim
                .substrate
                .entities
                .get_with_status(id)
                .map(|(object, status)| {
                    crate::sim::movement::ground_pose::object_world_z_leptons(
                        object,
                        status.on_bridge(),
                        terrain,
                    )
                })
        };
        // `0x006B77C7..0x006B77F7`: a wrapping DWORD subtraction, compared
        // signed with 0x14.
        location_z(child)
            .zip(location_z(self.owner_id))
            .map_or(0, |(child, owner)| child.wrapping_sub(owner))
    }

    fn launch(&mut self, child: u64, burst_parity: Option<i32>) {
        let rules = self.context.rules();
        let frame = self.sim.session.binary_frame();
        let Some(owner) = self.sim.substrate.entities.get(self.owner_id) else {
            return;
        };
        let owner_position = owner.position;
        // The Unlimbo direction: the owner's PrimaryFacing `Current()` rounded
        // to a DirType (`0x006B74E9..0x006B74FC`).
        let Some(launch_dir) = self
            .sim
            .substrate
            .entities
            .body_facing_dir(self.owner_id, frame)
        else {
            return;
        };
        let Some(launch) = launch_coordinate(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.session.binary_frame(),
            rules,
            self.owner_id,
            burst_parity,
        ) else {
            return;
        };
        // The child's Unlimbo (vt+0xD8, `0x006B7505`) at that coordinate and
        // direction, with no `0x00A8E7AC` raised: AircraftClass::Unlimbo
        // (`0x00414310`) reaches Object's class +1AC query (`0x005F4F1B`),
        // AircraftClass::Can_Enter_Cell, which can refuse it. The request
        // keeps the owner's coarse level; a `MissileSpawn=` type keeps its Z
        // whole (`unlimbo_z`), an aircraft's is replaced. A placed child snaps
        // its body to the direction (`0x006F6DAA`). The original ignores the
        // answer: a refused child stays in limbo where it was.
        let Some(mut requested) = self
            .sim
            .substrate
            .entities
            .get(child)
            .map(|child| child.position)
        else {
            return;
        };
        requested.put_location(launch);
        requested.copy_level_from(&owner_position);
        let context = self
            .context
            .reborrow()
            .with_unlimbo_facing(Some(launch_dir));
        let Some((position, placement)) = unlimbo_class_entry(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &mut self.sim.substrate.entities, &mut self.sim.substrate.slave_managers,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &mut self.sim.scenario_rng,
            &self.sim.fog,
            &self.sim.house_alliances,
            &*self.sim.team_script_vm,
            &self.sim.houses,
            self.sim.map.path_grid.as_deref(),
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.ares_firestorm,
            child,
            requested,
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return;
        };
        let _ = self.sim.try_reveal_entity_with_context(
            child,
            RevealRequest {
                position,
                placement,
                logic_eligible: true,
            },
            context,
        );
    }

    fn reset_owner_burst(&mut self) {
        if let Some(owner) = self.sim.substrate.entities.get_mut(self.owner_id) {
            owner.seldom.weapon_burst.reset();
        }
    }

    fn takeoff_anim(&mut self, child: u64) {
        // `AnimClass(V3TAKOFF, &Location, 2, 1, 0x600, -10, 0)`; `[0x00840098]`
        // names it too. The constructor draws only for `RandomRate=`,
        // `IsMeteor=` or `Bouncer=`, which retail `[V3TAKOFF]` leaves unset.
        // Ares names the child type's `Missile.TakeOffAnim` and puffs nothing
        // for a null one (SpawnManagerClass_Update_CustomMissileTakeoff
        // 10061410, hook 0x6B752E).
        let rules = self.context.rules();
        let Some((location, type_ref)) = self.sim.substrate.entities.get(child).map(|child| {
            (
                crate::sim::movement::ground_pose::position_world_coord(&child.position),
                child.type_ref(),
            )
        }) else {
            return;
        };
        let Some(anim) = rules
            .rocket_type_ext(self.sim.interner.resolve(type_ref))
            .takeoff_anim
        else {
            return;
        };
        spawn_named_anim(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.waves,
            &mut self.sim.map.resolved_terrain,
            &self.sim.map.shared_cell_dummy,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.map.smudge_grid,
            &mut self.sim.dirty_cells,
            &mut self.sim.alpha_shapes,
            rules,
            anim,
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            2,
            crate::sim::movement::rocket_movement::PUFF_DRAW_FLAGS,
            -10,
        );
    }

    fn set_destination(&mut self, child: u64, destination: SpawnDestination) {
        let rules = self.context.rules();
        let destination = match destination {
            // The Foot setter hands a missile's target coordinate to Rocket
            // Move_To (`rocket_movement::move_to`). Phobos
            // `MissileSpawnAttackCell` sends the target's centre cell instead
            // of the object, except for a Building, whose footprint stays the
            // target (`Hooks.BugFixes.cpp:869..878`).
            SpawnDestination::Target(target) => {
                let attack_cell =
                    rules.phobos() && rules.combat_damage.phobos_missile_spawn_attack_cell;
                target.map(|target| {
                    let requested = crate::sim::components::NavTargetRef::from(target);
                    if !attack_cell {
                        return requested;
                    }
                    let TargetKind::Entity(id) = target else {
                        return requested;
                    };
                    if let Some(entity) = self.sim.substrate.entities.get(id) {
                        if entity.category() == EntityCategory::Structure {
                            return requested;
                        }
                        return crate::sim::components::NavTargetRef::cell(
                            entity.position.rx(),
                            entity.position.ry(),
                        );
                    }
                    if let Some(terrain) = self.sim.terrain_objects.get(id) {
                        let (rx, ry) = terrain.cell();
                        return crate::sim::components::NavTargetRef::cell(rx, ry);
                    }
                    requested
                })
            }
            SpawnDestination::Adjacent(direction) => {
                let Some(owner) = self.sim.substrate.entities.get(self.owner_id) else {
                    return;
                };
                let (rx, ry) = adjacent_cell(owner.position.rx(), owner.position.ry(), direction);
                Some(crate::sim::components::NavTargetRef::cell(rx, ry))
            }
            // The NavCom is the owner itself, so the child heads for the
            // owner's vt+0x4C: a moving carrier's destination, a standing
            // one's center.
            SpawnDestination::Owner => Some(TargetKind::Entity(self.owner_id).into()),
        };
        self.sim
            .assign_aircraft_destination(child, destination, rules, self.context.effects());
    }

    fn queue_mission(&mut self, child: u64, mission: MissionType) {
        let _ = self.sim.mission_queue_exact(
            child,
            crate::sim::mission::MissionId::from_known(mission),
            0,
            self.sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider {
                rules: self.context.rules(),
            },
        );
    }

    fn assign_target(&mut self, child: u64, target: Option<TargetKind>) {
        let _ = self.sim.assign_target_represented(
            child,
            target,
            self.context.rules(),
            &mut FrameEffects::default(),
        );
    }

    /// Case 6's rearm (`0x006B788F..0x006B78AA`).
    fn refill(&mut self, child: u64) {
        let Some(strength) = self.child_type(child).map(|kind| kind.strength) else {
            return;
        };
        if let Some((entity, health)) = self.sim.substrate.entities.get_mut_with_health(child) {
            health.set(strength);
            if let Some(ammo) = entity.ammo_mut() {
                ammo.refill();
            }
            if let Some(est) = self.sim.substrate.entities.estimated_health_mut(child) {
                est.reset(strength);
            }
        }
    }

    fn uninit(&mut self, child: u64) {
        self.sim.uninit_with_context(child, self.context.reborrow());
    }

    fn push(&mut self, child: u64, target: Option<TargetKind>) {
        self.sim
            .kamikaze_push(child, target, self.context.rules(), self.context.effects());
    }

    fn restart_kamikaze(&mut self) {
        Simulation::kamikaze_restart_after_push(&self.sim.session, &mut self.sim.kamikaze);
    }

    fn kamikaze_remove(&mut self, child: u64) {
        self.sim.kamikaze.remove(child);
    }
}

/// The owners the constructor's fill reaches ([`commit_spawn_manager_pool`],
/// [`SpawnFill`]): the parent's manager and its children, the interner and
/// session the child order reads, and the constructor transaction for each
/// child.
struct PoolSpawn<'a, 'c> {
    substrate: &'a mut ObjectSubstrate,
    interner: &'a mut crate::sim::intern::StringInterner,
    session: &'a crate::sim::scenario_session::ScenarioSession,
    object_placement_scope: &'a ObjectPlacementScope,
    rng: &'a mut SimRng,
    native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
    houses: &'a mut Houses,
    planning: &'a mut PlanningState,
    owner_id: u64,
    context: UninitContext<'c>,
}

impl<'a, 'c> PoolSpawn<'a, 'c> {
    /// A host for a constructed parent that carries a manager
    /// ([`ObjectSubstrate::open_spawn_manager`]).
    fn new(
        substrate: &'a mut ObjectSubstrate,
        interner: &'a mut crate::sim::intern::StringInterner,
        session: &'a crate::sim::scenario_session::ScenarioSession,
        object_placement_scope: &'a ObjectPlacementScope,
        rng: &'a mut SimRng,
        native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
        houses: &'a mut Houses,
        planning: &'a mut PlanningState,
        owner_id: u64,
        context: UninitContext<'c>,
    ) -> Option<Self> {
        if !substrate.open_spawn_manager(owner_id) {
            return None;
        }
        Some(Self {
            substrate,
            interner,
            session,
            object_placement_scope,
            rng,
            native_unique_ids_slot,
            houses,
            planning,
            owner_id,
            context,
        })
    }

    fn sync_cache(&mut self) {
        self.substrate.sync_spawn_manager_cache(self.owner_id);
    }
}

impl SpawnPool for PoolSpawn<'_, '_> {
    fn manager(&mut self) -> &mut SpawnManagerState {
        self.substrate.opened_spawn_manager_mut(self.owner_id)
    }

    fn manager_ref(&self) -> &SpawnManagerState {
        self.substrate.opened_spawn_manager(self.owner_id)
    }
}

impl SpawnFill for PoolSpawn<'_, '_> {
    fn pool_is_spawn_missile(&self) -> bool {
        spawn_missile_pool(
            &*self.interner,
            self.context.rules(),
            self.manager_ref().spawn_type,
        )
    }

    fn create_child(&mut self) -> Option<u64> {
        let rules = self.context.rules();
        let order = ChildOrder::of(
            &mut *self.substrate,
            &*self.interner,
            self.session,
            rules,
            self.owner_id,
        )?;
        construct_resolved_object_limbo_at_height(
            &mut *self.substrate,
            &mut *self.interner,
            self.session,
            self.object_placement_scope,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.houses,
            &mut *self.planning,
            order.object,
            order.house,
            order.rx,
            order.ry,
            order.facing,
            order.z,
            rules,
            self.context.effects(),
        )
    }

    /// The constructor's fill Limbos only the child its `create_child` just
    /// built, which the constructor transaction stored in limbo
    /// (`ObjectLifecycle::reset_constructed`). Nothing that transaction runs
    /// after the store (the child's planning token, its own managers and
    /// their children, its airstrike manager, its base registration) reveals
    /// an object, so the Limbo finds the child in limbo and does nothing
    /// (`0x004DB266`, `0x006F6AC9`): the world Limbo [`WorldSpawn`] makes for
    /// a child out of limbo is never owed here.
    fn limbo(&mut self, child: u64) {
        debug_assert!(
            limbo_is_noop(&self.substrate.entities, child),
            "a constructed spawn stays in limbo until its pool's Limbo"
        );
    }

    fn adopt(&mut self, child: u64) {
        adopt_spawn(&mut self.substrate.entities, child, self.owner_id);
    }
}

/// The owners PointerExpired's arms reach from the broadcast's forward
/// ([`notify_pointer_expired`], [`SpawnQuery`]): the listener's manager, its
/// children's Health, the kamikaze tracker and the frame.
struct ExpirySpawn<'a> {
    substrate: &'a mut ObjectSubstrate,
    kamikaze: &'a KamikazeTracker,
    binary_frame: u32,
    owner_id: u64,
}

impl<'a> ExpirySpawn<'a> {
    /// A host for a listener that carries a manager
    /// ([`ObjectSubstrate::open_spawn_manager`]).
    fn new(
        substrate: &'a mut ObjectSubstrate,
        kamikaze: &'a KamikazeTracker,
        binary_frame: u32,
        owner_id: u64,
    ) -> Option<Self> {
        if !substrate.open_spawn_manager(owner_id) {
            return None;
        }
        Some(Self {
            substrate,
            kamikaze,
            binary_frame,
            owner_id,
        })
    }

    fn sync_cache(&mut self) {
        self.substrate.sync_spawn_manager_cache(self.owner_id);
    }
}

impl SpawnPool for ExpirySpawn<'_> {
    fn manager(&mut self) -> &mut SpawnManagerState {
        self.substrate.opened_spawn_manager_mut(self.owner_id)
    }

    fn manager_ref(&self) -> &SpawnManagerState {
        self.substrate.opened_spawn_manager(self.owner_id)
    }
}

impl SpawnQuery for ExpirySpawn<'_> {
    fn frame(&self) -> i32 {
        self.binary_frame as i32
    }

    fn is_owner(&self, id: u64) -> bool {
        id == self.owner_id
    }

    fn child_health(&self, child: u64) -> i32 {
        object_health(&self.substrate.entities, child)
    }

    fn child_tracked(&self, child: u64) -> bool {
        self.kamikaze.contains(child)
    }
}

/// What case 7's and the constructor's `CreateObject(owner's house)` (type
/// vt+0x8C) builds, which both fills' hosts hand the constructor transaction
/// ([`Simulation::construct_resolved_object_limbo_at_height`]): the pool's
/// AircraftType for the owner's house, at the owner's cell, height and body
/// facing.
struct ChildOrder<'r> {
    object: &'r crate::rules::object_type::ObjectType,
    house: InternedId,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
}

impl<'r> ChildOrder<'r> {
    /// The order for `owner_id`'s opened manager, which it reads as the
    /// hosts' `manager` does; `None` without the owner or for a `Spawns=`
    /// name that is no AircraftType.
    fn of(
        substrate: &mut ObjectSubstrate,
        interner: &crate::sim::intern::StringInterner,
        session: &crate::sim::scenario_session::ScenarioSession,
        rules: &'r RuleSet,
        owner_id: u64,
    ) -> Option<Self> {
        let spawn_type = substrate.opened_spawn_manager_mut(owner_id).spawn_type;
        let owner = substrate.entities.get(owner_id)?;
        let house = owner.owner();
        let (rx, ry, z) = (owner.position.rx(), owner.position.ry(), owner.position.z());
        let facing = substrate
            .entities
            .body_facing_byte(owner_id, session.binary_frame())?;
        let object = rules.object_in_category(
            crate::rules::object_type::ObjectCategory::Aircraft,
            interner.resolve(spawn_type),
        )?;
        Some(Self {
            object,
            house,
            rx,
            ry,
            facing,
            z,
        })
    }
}

/// An object's Health (`+0x6C`), 0 once it is gone.
fn object_health(entities: &crate::sim::entity_store::EntityStore, id: u64) -> i32 {
    entities.health(id).map_or(0, |health| health.current())
}

/// The pool's nodes are missiles ([`SpawnFill::pool_is_spawn_missile`]): the
/// pool's type has a kamikaze wait ([`RuleSet::spawn_missile_wait_frames`]).
fn spawn_missile_pool(
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    spawn_type: InternedId,
) -> bool {
    rules
        .spawn_missile_wait_frames(interner.resolve(spawn_type))
        .is_some()
}

/// FootClass::Limbo and TechnoClass::Limbo do nothing for an object already
/// in limbo (`0x004DB266`, `0x006F6AC9`); a child that is gone gets no Limbo
/// either.
fn limbo_is_noop(entities: &crate::sim::entity_store::EntityStore, child: u64) -> bool {
    entities
        .status(child)
        .is_none_or(crate::sim::entity_store::HotStatus::in_limbo)
}

/// [`SpawnFill::adopt`]: the child's SpawnOwner (`+0x2D4`) set to `owner`
/// (`0x006B7947`).
fn adopt_spawn(entities: &mut crate::sim::entity_store::EntityStore, child: u64, owner: u64) {
    if let Some(entity) = entities.get_mut(child) {
        // The SpawnOwner is a name the pointer-expiry index reads.
        let _ = entity.note_names();
        entity.seldom.spawn_owner_id.owner = Some(owner);
    }
}

/// The eight-direction cell step native uses for the owner-relative hold cell.
fn adjacent_cell(rx: u16, ry: u16, direction: u8) -> (u16, u16) {
    let (dx, dy) = DIRECTION_DELTAS[(direction & 7) as usize];
    (
        (rx as i32 + dx).max(0) as u16,
        (ry as i32 + dy).max(0) as u16,
    )
}

/// The coordinate `SpawnManagerClass::AI` case 0 unlimbos a slot's child at
/// (`0x006B73FC..0x006B74D7`).
///
/// - GetFLH (vt+0xB0) takes the owner's burst index: the slot's parity when
///   the launch set it, else the owner's own.
/// - GetFLH is asked for weapon 0 when GetWeapon(0) is `Spawner=`
///   (`+0x131`), else weapon 1 (`0x006B742A..0x006B7436`). Its base is the
///   owner type's `SecondSpawnOffset=` while the burst index is nonzero, else
///   zero (`0x006B743B..0x006B7492`).
/// - The Z gains [`LAUNCH_Z_LIFT_LEPTONS`]; a `CMislType=` pool's X and Y
///   lose [`CMISL_LAUNCH_OFFSET_LEPTONS`] (`0x006B74B9..0x006B74D7`).
///
/// Native comparison: tools/projectile_oracle/ifv_fire_coord.json
/// `spawn_launch` runs this block on retail V3, DRED and BSUB from the
/// missile-slot test to the Unlimbo call, then the burst reset.
///
/// GetWeapon(0) with no WeaponType faults natively (`0x006B742C` reads
/// through it); VERA asks for weapon 1 then.
///
/// RESIDUAL, inherited from the GetFLH port (GSI-08.04,
/// `util::flh_transform`): no slope tilt. Trigger: a launch from a sloped
/// cell, such as a V3 on a ramp. Effect: the missile unlimbos at the
/// flat-ground FLH, a lepton or two off. Frequency: launches from slopes.
/// Risk: the launch coordinate seeds the missile's hashed Location.
fn launch_coordinate(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner_id: u64,
    burst_parity: Option<i32>,
) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::combat::fire_coord;

    let spawn_type = entities
        .get(owner_id)
        .and_then(|owner| owner.spawn_manager())?
        .spawn_type;
    let owner = entities.get(owner_id)?;
    let owner_body_facing = entities.body_facing(owner_id)?;
    let owner_attack_target = entities.attack_target_of(owner_id);
    let obj = interner.object_type(owner.type_ref(), rules)?;
    let weapon = crate::sim::combat::combat_weapon::primary_for_tier(obj, owner.veterancy.rank())
        .and_then(|id| rules.weapon(id));
    let burst = burst_parity.unwrap_or_else(|| owner.seldom.weapon_burst.index());
    let base = if burst == 0 {
        Default::default()
    } else {
        fire_coord::firer_art(rules, obj)
            .map_or_else(Default::default, |art| art.second_spawn_offset)
    };
    let fire = fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &fire_coord::FireSource::of_entity(owner, owner_body_facing, owner_attack_target),
        obj,
        if weapon.is_some_and(|weapon| weapon.spawner) {
            0
        } else {
            1
        },
        burst,
        base,
    );
    let mut coord = crate::sim::components::DriveCoord {
        x: fire.coord.x,
        y: fire.coord.y,
        z: fire.coord.z.wrapping_add(LAUNCH_Z_LIFT_LEPTONS),
    };
    if cmisl_pool(interner, rules, spawn_type) {
        coord.x = coord.x.wrapping_sub(CMISL_LAUNCH_OFFSET_LEPTONS[0]);
        coord.y = coord.y.wrapping_sub(CMISL_LAUNCH_OFFSET_LEPTONS[1]);
    }
    Some(coord)
}

/// The pool's spawn type pointer against Rules' `CMislType=`, which case 0
/// tests for the launch offset (`0x006B74BC`) and for `V3TAKOFF`
/// (`0x006B7513`); a type name names one type, so the name compare is that
/// test. It stays separate from the family the pool's flag and kamikaze wait
/// read, so a mod whose CMislType is also its V3 or DMisl type keeps both.
fn cmisl_pool(
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    spawn_type: InternedId,
) -> bool {
    interner
        .resolve(spawn_type)
        .eq_ignore_ascii_case(&rules.missile_spawn.cmisl.type_name)
}
