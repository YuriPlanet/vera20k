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

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::RangeMemo;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::kamikaze::KamikazeTracker;
use crate::sim::mission::MissionType;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::PlanningState;
use crate::sim::world::construct_resolved_object_limbo_at_height;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    ObjectSubstrate, PlacementEvidence, RevealRequest, Simulation, UninitContext,
};
use crate::util::direction::DIRECTION_DELTAS;

pub(crate) use vera20k_sim_world::sim::spawn_manager_state::SpawnExpiryTail;
pub use vera20k_sim_world::sim::spawn_manager_state::SpawnOwner;
use vera20k_sim_world::sim::spawn_manager_state::{
    SpawnDestination, SpawnFill, SpawnHost, SpawnPool, SpawnQuery, ai, clear_all_targets,
    fill_slot_with_spawn_type, kill_all_spawns, pointer_expired_arms,
};
pub use vera20k_sim_world::sim::spawn_manager_state::{
    SpawnManagerMode, SpawnManagerState, SpawnSlot, SpawnSlotState,
};

#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_bridge_tests.rs"]
mod bridge_tests;
#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_oracle_tests.rs"]
mod oracle_tests;
#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_tests.rs"]
mod tests;

/// Frames the manager waits before its very first AI pass
/// (`UpdateTimer.Duration = 0x14` at construction).
const FIRST_UPDATE_DELAY_FRAMES: i32 = 20;
/// Leptons a launch adds to its GetFLH Z (`ADD EAX,0xa` at `0x006B74B2`).
const LAUNCH_Z_LIFT_LEPTONS: i32 = 10;
/// Recycle height tolerance (20 leptons) shared by the stock same-cell check
/// and Phobos' `dz < 20` arms.
const DOCK_HEIGHT_EPSILON_LEPTONS: i32 = 20;
/// X and Y a `CMislType=` launch takes off its GetFLH coordinate: the dwords
/// at `0x0084009C` and `0x008400A0` (`0x006B74C4`, `0x006B74CA`), 40 and 40 in
/// the retail bytes. Those two reads are their only references.
const CMISL_LAUNCH_OFFSET_LEPTONS: [i32; 2] = [40, 40];

// `clone_from` keeps the target's slot buffer, so a snapshot copy of the
// store reuses each pool's allocation.

/// World-owned parent spawn pools, keyed by the parent's stable id. This
/// table is the only owner; the entity carries no copy.
#[derive(Debug, Clone, Default)]
pub struct SpawnManagerStore {
    records: crate::sim::side_records::SideRecords<SpawnManagerState>,
}

/// Native `0x006B7D80` over `manager`'s slots: an in-flight child counts
/// outside limbo (+81) when its own type sets `MissileSpawn=` (+D68).
pub(crate) fn count_launched_missiles(
    manager: &SpawnManagerState,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> usize {
    manager.count_launched_missiles(|id| {
        entities
            .get_with_status(id)
            .filter(|(_, status)| !status.in_limbo())
            .and_then(|(child, _)| interner.object_type(child.type_ref(), rules))
            .is_some_and(|kind| kind.missile_spawn)
    })
}

impl SpawnManagerStore {
    /// Restart only the managers this store owns. Their links are unchanged.
    pub(crate) fn restart_after_player_load(&mut self, frame: i32) {
        for manager in self.records.values_mut() {
            manager.restart_timers_after_load(frame);
        }
    }

    pub(crate) fn records(&self) -> impl ExactSizeIterator<Item = (u64, &SpawnManagerState)> {
        self.records.iter()
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, SpawnManagerState>) {
        self.records.replace_from_btree(records);
    }

    pub fn get(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.records.get(owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, owner: u64, manager: SpawnManagerState) {
        self.records.insert(owner, manager);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn get_mut_for_test(&mut self, owner: u64) -> Option<&mut SpawnManagerState> {
        self.records.get_mut(owner)
    }

    /// Install the constructor's manager ([`init_spawn_manager`]) for `owner`.
    pub(crate) fn install(&mut self, owner: u64, manager: SpawnManagerState) {
        self.records.insert(owner, manager);
    }

    pub(crate) fn update<T>(
        &mut self,
        owner: u64,
        update: impl FnOnce(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        self.records.get_mut(owner).map(update)
    }

    fn remove(&mut self, owner: u64) {
        self.records.remove(owner);
    }
}

impl ObjectSubstrate {
    pub(crate) fn spawn_manager(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.spawn_managers.get(owner)
    }

    pub(crate) fn update_spawn_manager<T>(
        &mut self,
        owner: u64,
        update: impl FnOnce(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        self.spawn_managers.get(owner)?;
        if let Some(entity) = self.entities.get_mut(owner) {
            let _ = entity.note_names();
        }
        self.spawn_managers.update(owner, update)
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

    /// Whether `owner` carries a manager, whose table record a spawn host
    /// then reads and writes ([`Self::opened_spawn_manager`]).
    fn open_spawn_manager(&self, owner: u64) -> bool {
        self.spawn_managers.get(owner).is_some()
    }

    /// The record a spawn host opened ([`Self::open_spawn_manager`]) for a
    /// read, which leaves the owner untouched.
    fn opened_spawn_manager(&self, owner: u64) -> &SpawnManagerState {
        self.spawn_managers
            .records
            .get(owner)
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
            .get_mut(owner)
            .expect("a spawn manager keeps its owner for the call")
    }

    /// Free the pool slot of an aircraft that is leaving storage. The slot
    /// keeps a healthy child through PointerExpired, because its docking Limbo
    /// broadcasts too ([`pointer_expired_arms`]). A child deleted with Health
    /// left would then leave a slot that names a missing object, grounds the
    /// rest of the wing and makes the next save unloadable. A child forgets a
    /// carrier that cloaks, but under Ares keeps its slot there, so one
    /// without an owner is looked up in every pool.
    pub(crate) fn release_spawned_child(&mut self, child: u64, frame: i32) {
        let Some(entity) = self
            .entities
            .get(child)
            .filter(|entity| entity.category().is_aircraft())
        else {
            return;
        };
        let holds = |owner: &u64| {
            self.spawn_managers.get(*owner).is_some_and(|manager| {
                manager
                    .slots()
                    .iter()
                    .any(|slot| slot.spawn() == Some(child))
            })
        };
        let owner = match entity.seldom.spawn_owner_id.owner() {
            Some(owner) => Some(owner).filter(holds),
            None => self.spawn_managers.records.keys().find(holds),
        };
        if let Some(owner) = owner {
            self.update_spawn_manager(owner, |manager| manager.release_child(child, frame));
        }
    }

    pub(crate) fn remove_spawn_manager(&mut self, owner: u64) {
        self.spawn_managers.remove(owner);
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_spawn_managers(&self) {
        for owner in self.spawn_managers.records.keys() {
            debug_assert!(
                self.entities.get(owner).is_some(),
                "spawn manager table contains a missing owner"
            );
        }
    }
}

/// The `Spawns=` aircraft of a type that is built with a SpawnManager.
pub(crate) fn manager_spawn_type<'r>(
    obj: &'r crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> Option<&'r str> {
    let spawns = obj.spawns.as_deref()?;
    if obj.spawns_number <= 0 {
        return None;
    }
    // TechnoType ReadINI714E9E resolves Spawns through AircraftType67BD30; an unresolved
    // name leaves the pointer null and no manager is created.
    rules.object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, spawns)?;
    Some(spawns)
}

/// Intern the valid `Spawns.Queue` AircraftType names in authored order.
/// Phobos `ValueableVector<AircraftTypeClass*>` skips names `Find` rejects
/// without leaving placeholders, and `SpawnManagerClass_Update_Spawns` walks
/// the complete vector regardless of `SpawnsNumber`.
fn intern_spawn_queue_names(
    names: &[String],
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
) -> Vec<InternedId> {
    names
        .iter()
        .filter(|name| {
            rules
                .object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, name)
                .is_some()
        })
        .map(|name| interner.intern(name))
        .collect()
}

/// The Phobos queue child type for initial slot `index`, or the pool default.
fn queue_initial_type_names(
    names: &[String],
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    index: usize,
    default: InternedId,
) -> InternedId {
    if !rules.phobos() {
        return default;
    }
    intern_spawn_queue_names(names, rules, interner)
        .get(index)
        .copied()
        .unwrap_or(default)
}

fn queue_refill_type_names(
    names: &[String],
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    existing: &[Option<InternedId>],
    default: InternedId,
) -> InternedId {
    if !rules.phobos() {
        return default;
    }
    let queue = intern_spawn_queue_names(names, rules, interner);
    if queue.is_empty() {
        return default;
    }
    let mut counts: Vec<(InternedId, usize)> = Vec::new();
    for ty in existing.iter().flatten() {
        if let Some(entry) = counts.iter_mut().find(|(id, _)| id == ty) {
            entry.1 += 1;
        } else {
            counts.push((*ty, 1));
        }
    }
    for ty in queue {
        if let Some(entry) = counts.iter_mut().find(|(id, _)| *id == ty)
            && entry.1 > 0
        {
            entry.1 -= 1;
            continue;
        }
        return ty;
    }
    default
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
    let spawn_type_name = manager_spawn_type(obj, rules)?;

    let missile_family = rules.missile_spawn.family_of(spawn_type_name);
    // The node flag and the post-launch wait: the three Rules families, and
    // in an Ares game a `Missile.Custom` type ([`RuleSet::spawn_missile_wait_frames`]).
    let kamikaze_wait_frames = rules.spawn_missile_wait_frames(spawn_type_name);
    let is_missile_spawn = kamikaze_wait_frames.is_some();
    let frame = frame as i32;
    let slot_count = obj.spawns_number.max(0) as usize;
    let initial_count = if rules.phobos() {
        obj.phobos_spawner
            .initial_spawns_number(obj.spawns_number)
            .clamp(0, obj.spawns_number.max(0)) as usize
    } else {
        slot_count
    };
    let slots = (0..slot_count)
        // Stock enters every slot Regenerating so the world-owned constructor
        // transaction can fill it (`commit_spawn_manager_pool`). Phobos
        // `InitialSpawnsNumber` leaves slots past the initial count empty with
        // `SpawnTimer.Start(RegenRate)` (hook `0x6B6D44`).
        .map(|index| {
            if index < initial_count {
                SpawnSlot::regenerating(frame, is_missile_spawn)
            } else {
                SpawnSlot::deferred_regenerating(frame, obj.spawn_regen_rate, is_missile_spawn)
            }
        })
        .collect();

    Some(Box::new(SpawnManagerState::constructed(
        interner.intern(spawn_type_name),
        missile_family,
        obj.spawn_regen_rate,
        obj.spawn_reload_rate,
        kamikaze_wait_frames.unwrap_or(0),
        slots,
        frame,
        FIRST_UPDATE_DELAY_FRAMES,
    )))
}

// ---------------------------------------------------------------------------
// The original's bodies
// ---------------------------------------------------------------------------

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
        Some(entity) if entity.category().is_structure() => {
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
        // Phobos `TechnoExt::OnEarlyUpdate` -> `ApplySpawnLimitRange`: a live
        // target farther than the spawner weapon range is reset before the
        // manager's own AI pass.
        if rules.phobos() && host.spawner_limit_range_exceeded() {
            clear_all_targets(&mut host);
        }
        // The native range check (0x006B7B43) runs only on leaving Idle.
        // Check again before the wing can renew a pursuit or turn back
        // from its return flight. A cleared target uses the normal recall.
        // Only the distance counts: a carrier that passes a bridge does not
        // call its wing back.
        let manager = host.manager_ref();
        if rules.general.fix_original_bugs
            && manager.update_timer().expired(host.frame())
            && manager.mode() != SpawnManagerMode::Idle
            && let Some(target @ TargetKind::Entity(id)) =
                manager.queued_target().or(manager.current_target())
            && host
                .sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| !entity.category().is_structure())
            && !host.pool_is_spawn_missile()
            && !host.wing_reaches(target)
        {
            clear_all_targets(&mut host);
        }
        ai(&mut host);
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
    let initial_count = {
        let owner_type = substrate
            .entities
            .get(owner_id)
            .and_then(|owner| interner.object_type(owner.type_ref(), rules));
        match owner_type {
            Some(obj) if rules.phobos() => {
                obj.phobos_spawner
                    .initial_spawns_number(obj.spawns_number)
                    .clamp(0, obj.spawns_number.max(0)) as usize
            }
            _ => substrate
                .spawn_manager(owner_id)
                .map_or(0, |manager| manager.slots().len()),
        }
    };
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
    for index in 0..initial_count.min(host.manager_ref().slots().len()) {
        if host.manager_ref().slots()[index].spawn().is_none() {
            let spawn_type = host.initial_child_spawn_type(index);
            fill_slot_with_spawn_type(&mut host, index, spawn_type);
        }
    }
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
/// `UninitContext::new(rules)` and the caller's frame effects.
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
    pointer_expired_arms(&mut host, expired_id)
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
    }
}

/// Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:342..464`): the pool
/// of object `owner_id`, just converted into `destination`.
///
/// - Another `Spawns=` type, or no manager yet: the old pool dies
///   (`KillNodes`, [`kill_all_spawns`]) and the constructor's full pool
///   replaces it.
/// - The same type with another `SpawnsNumber=`: missing slots are added and
///   get their child after the new type's `SpawnRegenRate`; excess ones
///   leave from the end with their child ([`WorldSpawn::retire_child`]). The
///   manager keeps its own rates and targets, as Phobos leaves them.
/// - No `Spawns=`: the manager stays with its docked children, its target
///   is cleared and the children that are out are retired.
pub(crate) fn convert_spawn_manager(
    sim: &mut Simulation,
    owner_id: u64,
    destination: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session.binary_frame();
    let constructed = init_spawn_manager(destination, rules, &mut sim.interner, frame);
    let held = sim
        .substrate
        .spawn_manager(owner_id)
        .map(SpawnManagerState::spawn_type);
    let mut context = UninitContext::new(rules).with_effects(frame_effects);
    let Some(constructed) = constructed else {
        if let Some(mut host) = WorldSpawn::new(sim, owner_id, context) {
            clear_all_targets(&mut host);
            host.retire_launched_children();
        }
        return;
    };
    if held == Some(constructed.spawn_type()) {
        let Some(mut host) = WorldSpawn::new(sim, owner_id, context) else {
            return;
        };
        let count = constructed.slots().len();
        let missing = count.saturating_sub(host.manager_ref().slots().len());
        if missing > 0 {
            host.manager().add_regenerating_slots(
                missing,
                frame as i32,
                destination.spawn_regen_rate,
            );
        }
        while host.manager_ref().slots().len() > count {
            let slot = host.manager().pop_slot();
            if let Some(slot) = slot {
                host.retire_child(slot);
            }
        }
        return;
    }
    if held.is_some() {
        kill_all_spawns_with_context(sim, owner_id, context.reborrow());
    }
    if sim.substrate.entities.get(owner_id).is_none() {
        return;
    }
    // A slot's child is a name the pointer-expiry index reads.
    if let Some(entity) = sim.substrate.entities.get_mut(owner_id) {
        let _ = entity.note_names();
    }
    let initial_count = if rules.phobos() {
        destination
            .phobos_spawner
            .initial_spawns_number(destination.spawns_number)
            .clamp(0, destination.spawns_number.max(0)) as usize
    } else {
        destination.spawns_number.max(0) as usize
    };
    sim.substrate.spawn_managers.install(owner_id, *constructed);
    if let Some(mut host) = WorldSpawn::new(sim, owner_id, context) {
        for index in 0..initial_count.min(host.manager_ref().slots().len()) {
            let spawn_type = host.initial_child_spawn_type(index);
            fill_slot_with_spawn_type(&mut host, index, spawn_type);
        }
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

    /// The body of Phobos' `ApplyPoweredKillSpawns` after its offline test:
    /// `ResetTarget`, then the `Attacking`/`Returning` children receive their
    /// own Health through `C4Warhead` with ignored defenses and no passenger
    /// escape.
    fn apply_powered_kill_spawns(&mut self) {
        clear_all_targets(self);
        let children: Vec<u64> = self
            .manager_ref()
            .slots()
            .iter()
            .filter(|slot| {
                matches!(
                    slot.state(),
                    SpawnSlotState::Attacking | SpawnSlotState::ComingHome
                )
            })
            .filter_map(|slot| slot.spawn())
            .collect();
        for child in children {
            self.destroy_spawn_child(child);
        }
    }

    /// The Phobos type conversion's end of a child whose slot is gone
    /// (`Ext/Foot/Body.cpp:384..410`): it forgets its owner, then a docked
    /// one, or a missile still on its launcher, which leaves the kamikaze
    /// tracker, UnInits; a launched missile takes its own Health through
    /// `C4Warhead`; an aircraft crashes.
    fn retire_child(&mut self, slot: SpawnSlot) {
        let Some(child) = slot.spawn() else {
            return;
        };
        let Some((entity, status)) = self.sim.substrate.entities.get_mut_with_status(child) else {
            return;
        };
        let docked = status.in_limbo()
            || matches!(
                slot.state(),
                SpawnSlotState::ReadyDocked
                    | SpawnSlotState::Reloading
                    | SpawnSlotState::KamikazeWait
            );
        let _ = entity.note_names();
        entity.seldom.spawn_owner_id.forget();
        if docked {
            if slot.state() == SpawnSlotState::KamikazeWait {
                self.kamikaze_remove(child);
            }
            self.uninit(child);
        } else if slot.is_missile_spawn() {
            self.destroy_spawn_child(child);
        } else {
            let rules = self.context.rules();
            self.sim
                .foot_crash(child, None, rules, self.context.effects());
        }
    }

    /// The pool of a type without `Spawns=` (`Ext/Foot/Body.cpp:428..463`):
    /// every child that is out is retired and its slot regenerates.
    fn retire_launched_children(&mut self) {
        let frame = self.frame();
        for index in 0..self.manager_ref().slots().len() {
            let slot = self.manager_ref().slots()[index];
            if slot.spawn().is_some()
                && !matches!(
                    slot.state(),
                    SpawnSlotState::ReadyDocked
                        | SpawnSlotState::Reloading
                        | SpawnSlotState::Regenerating
                )
            {
                let slot = self.manager().vacate_slot(index, frame);
                self.retire_child(slot);
            }
        }
    }

    /// Phobos `SpawnManagerClass_AI_UseTurretFacing` (`0x6B74F0`): the launch
    /// direction is the owner's turret facing when `HasTurret()` and
    /// `Spawner.UseTurretFacing` are true, else its body facing.
    fn owner_launch_facing_dir(&self, frame: u32, rules: &RuleSet) -> Option<u8> {
        if rules.phobos()
            && let Some(owner) = self.sim.substrate.entities.get(self.owner_id)
            && let Some(obj) = self.owner_type()
            && obj.phobos_spawner.use_turret_facing(&rules.phobos_globals)
        {
            let has_turret = if owner.category().is_structure() {
                owner
                    .building_upgrades()
                    .has_turret(obj, rules, &self.sim.interner)
            } else {
                obj.has_turret
            };
            if has_turret {
                let raw = owner
                    .barrel_facing
                    .as_ref()
                    .map_or(0, |barrel| barrel.current(frame));
                return Some(crate::util::direction_tables::round_facing16_to_8(raw));
            }
        }
        self.sim
            .substrate
            .entities
            .body_facing_dir(self.owner_id, frame)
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

    /// Phobos `TechnoExt::ApplySpawnLimitRange`: whether the owner's live
    /// manager target lies beyond its spawner-weapon range plus
    /// `Spawner.ExtraLimitRange` cells.
    fn spawner_limit_range_exceeded(&self) -> bool {
        let rules = self.context.rules();
        if !rules.phobos() {
            return false;
        }
        let Some(owner_type) = self.owner_type() else {
            return false;
        };
        if !owner_type.phobos_spawner.limit_range {
            return false;
        }
        let Some(target) = self.manager_ref().current_target() else {
            return false;
        };
        let Some(owner) = self.sim.substrate.entities.get(self.owner_id) else {
            return false;
        };
        let elite =
            owner.veterancy.rank_kind() == crate::sim::combat::veterancy::VeterancyRank::Elite;
        let multi_weapon = owner_type.multi_weapon_active(rules)
            || (owner_type.turret_count > 0 && owner_type.weapon_count > 0);
        let weapon_count = if multi_weapon {
            owner_type.weapon_count.max(0) as usize
        } else {
            2
        };
        let weapon_name = |index: usize| -> Option<&str> {
            if elite
                && let Some(name) = owner_type.elite_weapon_at(index)
                && rules.weapon(name).is_some()
            {
                return Some(name);
            }
            owner_type.weapon_at(index)
        };
        let mut range = 0i32;
        for index in 0..weapon_count {
            if let Some(weapon) = weapon_name(index).and_then(|name| rules.weapon(name))
                && weapon.spawner
                && weapon.range_leptons > range
            {
                range = weapon.range_leptons;
            }
        }
        range = range.wrapping_add(
            owner_type
                .phobos_spawner
                .extra_limit_range
                .wrapping_mul(crate::util::lepton::LEPTONS_PER_CELL_I32),
        );
        let distance = crate::sim::combat::object_distance_to(
            self.owner_id,
            &target,
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
            &self.sim.projectiles,
            self.sim.map.resolved_terrain.as_ref(),
        );
        distance.is_some_and(|distance| distance > range)
    }

    /// Whether the target is still in the carrier's range for aircraft that
    /// are out.
    fn wing_reaches(&self, target: TargetKind) -> bool {
        self.selected_weapon_reaches(target, &mut RangeMemo::for_launched_wing(), None)
    }

    fn selected_weapon_reaches(
        &self,
        target: TargetKind,
        memo: &mut RangeMemo,
        world: Option<&crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld<'_>>,
    ) -> bool {
        let rules = self.context.rules();
        let Some(terrain) = self.sim.map.resolved_terrain.as_ref() else {
            return false;
        };
        let sim = &*self.sim;
        crate::sim::combat::in_range::can_fire_at_target_kept(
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
            memo,
            world,
        )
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
            self.manager_ref().spawn_type(),
        )
    }

    fn initial_child_spawn_type(&mut self, index: usize) -> InternedId {
        let rules = self.context.rules();
        let default = self.manager_ref().spawn_type();
        let Some(names) = self
            .sim
            .substrate
            .entities
            .get(self.owner_id)
            .and_then(|owner| {
                let obj = self.sim.interner.object_type(owner.type_ref(), rules)?;
                Some(obj.phobos_spawner.spawns_queue.clone())
            })
        else {
            return default;
        };
        queue_initial_type_names(&names, rules, &mut self.sim.interner, index, default)
    }

    fn fill_child_spawn_type(&mut self, _index: usize) -> InternedId {
        let rules = self.context.rules();
        let default = self.manager_ref().spawn_type();
        let Some(names) = self
            .sim
            .substrate
            .entities
            .get(self.owner_id)
            .and_then(|owner| {
                let obj = self.sim.interner.object_type(owner.type_ref(), rules)?;
                Some(obj.phobos_spawner.spawns_queue.clone())
            })
        else {
            return default;
        };
        let existing: Vec<Option<InternedId>> = self
            .manager_ref()
            .slots()
            .iter()
            .map(|slot| {
                slot.spawn()
                    .and_then(|id| self.sim.substrate.entities.get(id).map(|e| e.type_ref()))
            })
            .collect();
        queue_refill_type_names(&names, rules, &mut self.sim.interner, &existing, default)
    }

    fn create_child(&mut self, spawn_type: InternedId) -> Option<u64> {
        let rules = self.context.rules();
        let order = ChildOrder::of(
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.session,
            rules,
            self.owner_id,
            spawn_type,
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
    fn holds_at_launch_cell(&self) -> bool {
        self.context.rules().phobos()
    }

    fn pool_is_cmisl(&self) -> bool {
        let rules = self.context.rules();
        cmisl_pool(&self.sim.interner, rules, self.manager_ref().spawn_type())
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
        crate::sim::combat::combat_weapon::own_primary(owner, self.owner_type()?, rules)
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
        let sim = &*self.sim;
        let selection_world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
            houses: &sim.houses,
            bombs: &sim.bombs,
            occupancy: Some(&sim.substrate.occupancy),
        };
        self.selected_weapon_reaches(target, &mut RangeMemo::default(), Some(&selection_world))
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
        // to a DirType (`0x006B74E9..0x006B74FC`), or Phobos's
        // SecondaryFacing current value when `Spawner.UseTurretFacing`.
        let Some(launch_dir) = self.owner_launch_facing_dir(frame, rules) else {
            return;
        };
        let Some(launch) = launch_coordinate(
            &self.sim.substrate.entities,
            &self.sim.substrate.spawn_managers,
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
        // whole (`unlimbo_z`), an aircraft's is replaced unless Ares is on. A
        // placed child snaps its body to the direction (`0x006F6DAA`). The
        // original ignores the answer: a refused child stays in limbo where it
        // was.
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
            &mut self.sim.substrate.entities,
            &mut self.sim.substrate.slave_managers,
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
                    if !attack_cell && !rules.general.fix_original_bugs {
                        return requested;
                    }
                    let TargetKind::Entity(id) = target else {
                        return requested;
                    };
                    if let Some(entity) = self.sim.substrate.entities.get(id) {
                        if entity.category().is_structure() {
                            return requested;
                        }
                        // A moving Foot can supply its next waypoint, and
                        // a departing plane can reject the object order
                        // altogether, leaving Retreat to aim the rocket.
                        if !attack_cell
                            && !entity.category().is_aircraft()
                            && !entity.locomotor.as_ref().is_some_and(|loco| {
                                loco.jumpjet_runtime().is_some()
                                    && entity.navigation.nav_com().is_some()
                            })
                        {
                            return requested;
                        }
                        return crate::sim::components::NavTargetRef::cell(
                            entity.position.rx(),
                            entity.position.ry(),
                        );
                    }
                    if attack_cell && let Some(terrain) = self.sim.terrain_objects.get(id) {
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
            SpawnDestination::Owner => {
                let Some((owner, status)) =
                    self.sim.substrate.entities.get_with_status(self.owner_id)
                else {
                    return;
                };
                // An aircraft rejects an airborne object as a destination.
                // Ares recalls it to the carrier's current cell instead.
                // Each recall follows the carrier as it moves.
                if rules.ares()
                    && crate::sim::movement::air_movement::is_high_flying(
                        owner,
                        status,
                        self.sim.map.resolved_terrain.as_ref(),
                        Some((rules, &self.sim.interner)),
                    )
                {
                    // Phobos `Spawner.RecycleCoord`: keep the SpawnOwner object
                    // destination when the carrier sets a recycle FLH, so the
                    // FootClass_SetDestination hook (0x4D962B) applies its
                    // offset; otherwise Ares recalls to the carrier's cell.
                    let recycle_flh = rules.phobos()
                        && self
                            .sim
                            .interner
                            .object_type(owner.type_ref(), rules)
                            .is_some_and(|kind| kind.phobos_spawner.has_recycle_coord());
                    if recycle_flh {
                        Some(TargetKind::Entity(self.owner_id).into())
                    } else {
                        Some(crate::sim::components::NavTargetRef::cell(
                            owner.position.rx(),
                            owner.position.ry(),
                        ))
                    }
                } else {
                    Some(TargetKind::Entity(self.owner_id).into())
                }
            }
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

    fn queue_mission_now(&mut self, child: u64, mission: MissionType) {
        let _ = self.sim.mission_queue_exact(
            child,
            crate::sim::mission::MissionId::from_known(mission),
            1,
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

    fn clear_returning_from_attack_run(&mut self, child: u64) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(child)
            && entity.mission_leaf.as_aircraft().is_some()
        {
            entity
                .mission_leaf
                .set_aircraft_returning_from_attack_run(false);
        }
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

    fn spawner_delay_frames_override(&self) -> Option<i32> {
        let rules = self.context.rules();
        rules
            .phobos()
            .then(|| {
                self.owner_type()
                    .and_then(|obj| obj.phobos_spawner.delay_frames)
            })
            .flatten()
    }

    fn attack_immediately(&self) -> bool {
        let rules = self.context.rules();
        rules.phobos()
            && self
                .owner_type()
                .is_some_and(|obj| obj.phobos_spawner.attack_immediately(&rules.phobos_globals))
    }

    fn should_recycle(&self, child: u64) -> bool {
        let rules = self.context.rules();
        if !rules.phobos() {
            return self.child_cell(child) == self.owner_cell()
                && self.child_height_over_owner(child) < DOCK_HEIGHT_EPSILON_LEPTONS;
        }
        let Some(owner_type) = self.owner_type() else {
            return false;
        };
        let spawner = &owner_type.phobos_spawner;
        let Some((child_coord, _)) = self.sim.substrate.entities.get_with_status(child) else {
            return false;
        };
        let child_coord = child_coord.position;
        let Some((owner, _status)) = self.sim.substrate.entities.get_with_status(self.owner_id)
        else {
            return false;
        };
        let owner_coord = crate::sim::movement::ground_pose::position_world_coord(&owner.position);
        let on_turret = spawner.recycle_on_turret(&rules.phobos_globals);
        let recycle_point = if spawner.has_recycle_coord() {
            let fire = crate::sim::combat::fire_coord::FireSource::of_entity(
                owner,
                self.sim
                    .substrate
                    .entities
                    .body_facing(self.owner_id)
                    .unwrap_or_default(),
                self.sim.substrate.entities.attack_target_of(self.owner_id),
            );
            crate::sim::combat::fire_coord::laser_trail_coordinate(
                &self.sim.substrate.entities,
                &self.sim.interner,
                &self.sim.terrain_objects,
                self.sim.map.resolved_terrain.as_ref(),
                self.sim.session.binary_frame(),
                rules,
                &fire,
                owner_type,
                spawner.recycle_coord,
                on_turret,
            )
        } else {
            crate::sim::projectile::ProjectileCoord::new(
                owner_coord.x,
                owner_coord.y,
                owner_coord.z,
            )
        };
        let child_position = crate::sim::movement::ground_pose::position_world_coord(&child_coord);
        let dx = child_position.x.wrapping_sub(recycle_point.x);
        let dy = child_position.y.wrapping_sub(recycle_point.y);
        let dz = child_position.z.wrapping_sub(recycle_point.z);
        let range = spawner.recycle_range(&rules.phobos_globals);
        if range < 0 {
            if owner.category().is_structure() {
                dx <= 182 && dy <= 182 && dz < 20
            } else {
                self.child_cell(child) == self.owner_cell() && dz < 20
            }
        } else {
            let distance = (f64::from(dx) * f64::from(dx)
                + f64::from(dy) * f64::from(dy)
                + f64::from(dz) * f64::from(dz))
            .sqrt();
            distance <= f64::from(range)
        }
    }

    fn prepare_recycle(&mut self, child: u64) {
        let rules = self.context.rules();
        if !rules.phobos() {
            return;
        }
        let spawner = self.owner_type().map(|obj| obj.phobos_spawner.clone());
        let Some(spawner) = spawner else {
            return;
        };
        let Some((location, child_type, owner_house)) =
            self.sim.substrate.entities.get(child).map(|entity| {
                let coord =
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                (coord, entity.type_ref(), entity.owner())
            })
        else {
            return;
        };
        let _ = child_type;
        if !spawner.recycle_anim.is_empty()
            && let Some(anim_type) = crate::sim::anim_class::pick_random_anim_type(
                &mut self.sim.interner,
                &mut self.sim.scenario_rng,
                rules,
                &spawner.recycle_anim,
            )
        {
            crate::sim::anim_class::spawn_named_anim_with_owner(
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
                &mut self.sim.map.resolved_terrain,
                &self.sim.map.shared_cell_dummy,
                &mut self.sim.map.overlay_grid,
                &mut self.sim.map.smudge_grid,
                &mut self.sim.dirty_cells,
                &mut self.sim.alpha_shapes,
                rules,
                anim_type,
                crate::sim::anim_class::AnimWorldCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                },
                0,
                0x600,
                0,
                crate::sim::anim_class::NamedAnimOwner::PhobosRandomAnimWithInvoker {
                    owner: Some(owner_house),
                    invoker: Some(child),
                    invoker_house: Some(owner_house),
                    owned_object: false,
                    houses: &self.sim.houses,
                },
            );
        }
        let Some(owner_coord) =
            self.sim.substrate.entities.get(self.owner_id).map(|owner| {
                crate::sim::movement::ground_pose::position_world_coord(&owner.position)
            })
        else {
            return;
        };
        crate::sim::movement::ground_pose::foot_set_location(
            &mut self.sim.substrate.entities,
            child,
            crate::sim::components::DriveCoord {
                x: owner_coord.x,
                y: owner_coord.y,
                z: owner_coord.z,
            },
            rules,
            &self.sim.interner,
        );
    }

    fn promote_spawns(&mut self) {
        let rules = self.context.rules();
        if !rules.phobos() {
            return;
        }
        let applies = self.owner_type().is_some_and(|obj| {
            obj.phobos_spawner
                .promote_include_spawns(&rules.phobos_globals)
        });
        if !applies {
            return;
        }
        let Some(owner_vet) = self
            .sim
            .substrate
            .entities
            .get(self.owner_id)
            .map(|owner| owner.veterancy.raw())
        else {
            return;
        };
        let children: Vec<u64> = self
            .manager_ref()
            .slots()
            .iter()
            .filter_map(SpawnSlot::spawn)
            .collect();
        let owner_value = f32::from_bits(owner_vet.bits());
        for child in children {
            let Some(child_vet) = self
                .sim
                .substrate
                .entities
                .get(child)
                .map(|entity| entity.veterancy.raw())
            else {
                continue;
            };
            let child_value = f32::from_bits(child_vet.bits());
            if child_value < owner_value {
                let diff = owner_value - child_value;
                if let Some(veterancy) = self
                    .sim
                    .substrate
                    .entities
                    .get_mut(child)
                    .map(|entity| &mut entity.veterancy)
                {
                    veterancy.add_promotion_experience(
                        crate::util::native_x87::NativeF64Bits::from_bits(
                            f64::from(diff).to_bits(),
                        ),
                        rules.general.veteran_cap,
                    );
                }
            }
        }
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
            self.manager_ref().spawn_type(),
        )
    }

    fn initial_child_spawn_type(&mut self, index: usize) -> InternedId {
        let rules = self.context.rules();
        let default = self.manager_ref().spawn_type();
        let Some(names) = self
            .substrate
            .entities
            .get(self.owner_id)
            .and_then(|owner| {
                let obj = self.interner.object_type(owner.type_ref(), rules)?;
                Some(obj.phobos_spawner.spawns_queue.clone())
            })
        else {
            return default;
        };
        queue_initial_type_names(&names, rules, &mut *self.interner, index, default)
    }

    fn fill_child_spawn_type(&mut self, _index: usize) -> InternedId {
        let rules = self.context.rules();
        let default = self.manager_ref().spawn_type();
        let Some(names) = self
            .substrate
            .entities
            .get(self.owner_id)
            .and_then(|owner| {
                let obj = self.interner.object_type(owner.type_ref(), rules)?;
                Some(obj.phobos_spawner.spawns_queue.clone())
            })
        else {
            return default;
        };
        let existing: Vec<Option<InternedId>> = self
            .manager_ref()
            .slots()
            .iter()
            .map(|slot| {
                slot.spawn()
                    .and_then(|id| self.substrate.entities.get(id).map(|e| e.type_ref()))
            })
            .collect();
        queue_refill_type_names(&names, rules, &mut *self.interner, &existing, default)
    }

    fn create_child(&mut self, spawn_type: InternedId) -> Option<u64> {
        let rules = self.context.rules();
        let order = ChildOrder::of(
            &mut *self.substrate,
            &*self.interner,
            self.session,
            rules,
            self.owner_id,
            spawn_type,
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
        spawn_type: InternedId,
    ) -> Option<Self> {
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
        entity.seldom.spawn_owner_id.launched_by(owner);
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
    spawn_managers: &SpawnManagerStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner_id: u64,
    burst_parity: Option<i32>,
) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::combat::fire_coord;

    let spawn_type = spawn_managers.get(owner_id)?.spawn_type();
    let owner = entities.get(owner_id)?;
    let owner_body_facing = entities.body_facing(owner_id)?;
    let owner_attack_target = entities.attack_target_of(owner_id);
    let obj = interner.object_type(owner.type_ref(), rules)?;
    let weapon = crate::sim::combat::combat_weapon::own_primary(owner, obj, rules);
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
