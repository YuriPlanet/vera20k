//! Unified entity struct replacing hecs ECS components.
//!
//! All 31 former ECS components are fields on `GameEntity`. Always-present
//! data is stored directly; optional/conditional components use `Option<T>`.
//! Zero-size markers (Selected, Repairing, VoxelModel/SpriteModel) become bools.
//!
//! ## Why plain structs?
//! - Deterministic iteration (sorted by stable_id) without per-query sorting
//! - Direct field access (`entity.position`) instead of `world.get::<&Position>(e)`
//! - No two-phase snapshot patterns needed for simple mutations
//! - Simpler borrow checker interactions than ECS archetype queries
//!
//! ## Dependency rules
//! - Part of sim/ — depends on map/ (EntityCategory), sim/components, sim/locomotor,
//!   sim/combat (TarCom), sim/animation, sim/miner, and special movement modules.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::entities::EntityCategory;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::anim_class::DamageFires;
use crate::sim::animation::Animation;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime, StealthAbility};
use crate::sim::combat::base_defense_response::BaseDefenseResponseState;
use crate::sim::combat::gattling::GattlingState;
use vera20k_sim_world::sim::combat::parasite_state::{FootParasite, ParasiteState};
use crate::sim::combat::{BerserkState, Health};
use crate::sim::components::{NavigationState, Position};
use crate::sim::entity_store::HotStatus;
use crate::sim::intern::InternedId;
use crate::sim::locomotor_lift::LocomotorLift;
use crate::sim::mission::{MissionCom, MissionLeafState, MissionType};
use crate::sim::movement::fly_height::FlightAttitude;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::passenger::PassengerRole;
use crate::sim::radio::Contacts;
use crate::sim::rocking::RockingState;
use crate::sim::superweapon::invulnerability::InvulnerabilityState;
use crate::sim::temporal::TemporalState;
use crate::sim::world::SinkingState;
use crate::util::sparse::{Sparse, SparseDefault};

mod attach_effect;
mod distributed_fire;
mod emp;
mod foot_air;
mod pip_fill;
mod type_conversion;
/// The bomb an old `0xE033_4F41` save wrote in each entity's cache reaches
/// the converter through this map, not through a field on [`GameEntity`].
/// Decoding sets the entity id from the preceding `stable_id`, so the
/// zero-sized wire slot can hand the record to the snapshot's store owner.
mod legacy_bomb_wire;
mod legacy_miner_wire;
mod legacy_slave_wire;

/// The five manager records that still have an entity read/save cache
/// (miner, capture, spawn, cloak and bomb) belong to world-owned stores now.
/// A current save omits them and restores them from `manager_stores`; an old
/// save still carries them, so the historical codec reads and writes them.
/// The slave manager dropped its cache in #5486 and uses
/// [`legacy_slave_wire`].
mod legacy_manager_cache {
    use std::marker::PhantomData;

    use serde::Deserialize;
    use serde::de::{self, Visitor};

    use crate::util::save_codec;

    pub(super) fn absent<T>(_value: &T) -> bool {
        !save_codec::historical_layout()
    }

    pub(super) fn deserialize<'de, D, T>(deserializer: D) -> Result<Option<Box<T>>, D::Error>
    where
        D: de::Deserializer<'de>,
        T: Deserialize<'de>,
    {
        if save_codec::historical_layout() {
            Option::<Box<T>>::deserialize(deserializer)
        } else {
            deserializer.deserialize_unit_struct("ManagerCache", Absent(PhantomData))
        }
    }

    struct Absent<T>(PhantomData<T>);

    impl<'de, T> Visitor<'de> for Absent<T> {
        type Value = Option<Box<T>>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("no manager cache in this layout")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
}

mod wire;
mod save_order;
pub use save_order::read_early_columns;
pub(crate) use distributed_fire::DistributedFireCandidate;
pub use pip_fill::rounded_pip_quantity;
pub(in crate::sim) use type_conversion::LiveTypeStore;
pub use wire::{GameEntityWire, GameEntityWireRef};

use crate::sim::object_fall::ObjectFallState;

/// The barrel elevation's rate: the TechnoClass constructor passes 3
/// (`PUSH 3` at `0x006F2EDE`) to `FacingClass(int) @ 0x004C91E0`.
const BARREL_ELEVATION_ROT: i32 = 3;

/// A level barrel: the draw pitches by `d32 - 8`, which is zero at `0x4000`.
pub const BARREL_LEVEL: u16 = 0x4000;

/// The elevation Unlimbo turns a barrel toward: level minus the low byte of
/// `FireAngle=` shifted up a byte (`MOV CH, byte [Type+0x3D0]` at
/// `0x006F6DD9`, `SUB` at `0x006F6DDF`), kept to a word.
pub fn unlimbo_barrel_target(fire_angle: i32) -> u16 {
    BARREL_LEVEL.wrapping_sub(u16::from(fire_angle as u8) << 8)
}

pub(crate) use crate::sim::gate_runtime::BuildingGateRuntime;
pub(crate) use attach_effect::apply_ares_attach_effect_detonation;
pub(crate) use attach_effect::destroy_ares_attach_effects;
pub(crate) use attach_effect::limbo_ares_attach_effects;
pub(crate) use attach_effect::update_ares_attach_effects;
pub(crate) use attach_effect::validate_attached_stats_after_restore;
pub(crate) use emp::ares_cell_spread_items;
pub(crate) use emp::ares_cell_spread_technos;
pub(crate) use emp::copy_ares_emp_to_undeployed;
pub(crate) use emp::finish_ares_emp_recovery;
pub(crate) use emp::update_ares_emp_operability;
pub(crate) use type_conversion::ares_surface_conversion;
pub(crate) use type_conversion::store_techno_type;

/// Constructor state captured while a generated-map Techno still owns the
/// launch-time Scenario cursor. Projection validates all identity fields
/// before installing the already-consumed word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedTechnoInit {
    pub entity_index: usize,
    pub techno_type: String,
    pub cell: (u16, u16),
    pub techno_ctor_random_word: u16,
    pub native_unique_id: i32,
}

/// The two evidence-backed ways a live Techno obtains its persistent
/// constructor word. Only `FreshScenario` is allowed to advance Scenario RNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TechnoConstructorInit {
    FreshScenario,
    PreconsumedGenerated(GeneratedTechnoInit),
}

/// One object's +214 and network-game local group slot, read together when a
/// conversion copies them to its new object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObjectGroupCopy {
    object_group: i32,
    local_control_group: Option<i32>,
}

pub(crate) use vera20k_sim_world::sim::authority_tokens::NameNote;

/// [`GameEntity::names_unread`]: set while the pointer-expiry index has not
/// read the entity since its names may have changed. A new, copied or
/// loaded entity is unread.
struct NamesUnread(bool);

/// Transient: no two entities differ by it in a debug print.
impl std::fmt::Debug for NamesUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NamesUnread")
    }
}

impl Default for NamesUnread {
    fn default() -> Self {
        Self(true)
    }
}

impl Clone for NamesUnread {
    fn clone(&self) -> Self {
        Self(true)
    }
}

/// Bitmask flags on [`GameEntity`] summarizing whether rare fire-error fields
/// inside `Box<Seldom>` deviate from their defaults. A clear bit guarantees
/// the corresponding field is at its default, allowing hot combat and scan
/// loops to skip dereferencing `Box<Seldom>`.
const SELDOM_FIRE_TETHER: u8 = 1 << 0;
const SELDOM_FIRE_SLAVE: u8 = 1 << 1;
const SELDOM_FIRE_PARTICLES: u8 = 1 << 2;
const SELDOM_FIRE_AMMO: u8 = 1 << 3;
const SELDOM_FIRE_WEAPON_NUMBER: u8 = 1 << 4;
const SELDOM_FIRE_ARES_DISABLE_WEAPONS: u8 = 1 << 5;
const SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS: u8 = 1 << 6;
const SELDOM_FIRE_MODULE_MODIFIERS: u8 = 1 << 7;

const fn seldom_fire_flags_conservative() -> u8 {
    u8::MAX
}

/// Test-only dirty bitmask set when legacy test fixtures mutate
/// `seldom.tether`, `seldom.slave`, or `seldom.*_particle_system` directly
/// rather than through [`GameEntity`]'s synchronized mutators. Always `0`
/// (compiled out) in production builds.
#[cfg(any(test, feature = "test-support"))]
static TEST_SELDOM_FIRE_DIRTY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[inline]
fn test_seldom_fire_dirty_mask() -> u8 {
    #[cfg(any(test, feature = "test-support"))]
    {
        TEST_SELDOM_FIRE_DIRTY.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        0
    }
}

/// Read-only view of [`crate::sim::radio::Tether`] inside [`Seldom`].
/// Production mutations go through [`GameEntity`] so `seldom_fire_flags` stays
/// compiler-enforced in sync.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TetherSlot {
    inner: crate::sim::radio::Tether,
}

impl TetherSlot {
    /// The partner whose tether set the latch, while it is set.
    #[inline]
    pub const fn partner(self) -> Option<u64> {
        self.inner.partner()
    }

    /// Legacy fixture helper; marks the test-only dirty mask so cached reads
    /// fall back to `Seldom` while keeping production mutations compiler-checked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, partner: Option<u64>) {
        TEST_SELDOM_FIRE_DIRTY.fetch_or(SELDOM_FIRE_TETHER, std::sync::atomic::Ordering::Relaxed);
        self.inner.set_for_test(partner);
    }
}

/// Read-only view of `Sparse<SlaveLink>` inside [`Seldom`].
/// Production mutations go through [`GameEntity`] so `seldom_fire_flags` stays
/// compiler-enforced in sync.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SlaveSlot {
    inner: Sparse<crate::sim::slave_manager::SlaveLink>,
}

impl SlaveSlot {
    /// The master whose manager holds this slave.
    #[inline]
    pub fn owner(&self) -> Option<u64> {
        self.inner.owner()
    }

    /// The storage bales the slave carries.
    #[inline]
    pub fn cargo(&self) -> &[crate::sim::miner::CargoBale] {
        self.inner.cargo()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn add_bales(&mut self, bale: crate::sim::miner::CargoBale, amount: u16) {
        self.inner.add_bales(bale, amount);
    }
}

/// Read-only view of `Sparse<AttachedParticleSystem>` inside [`Seldom`].
/// Production mutations go through [`GameEntity`] so `seldom_fire_flags` stays
/// compiler-enforced in sync.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct ParticleSystemSlot {
    inner: Sparse<crate::sim::particles::spawn::AttachedParticleSystem>,
}

impl ParticleSystemSlot {
    #[inline]
    pub(crate) fn system(&self) -> Option<u64> {
        self.inner.system()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn bind(&mut self, system: Option<u64>, note: NameNote) {
        TEST_SELDOM_FIRE_DIRTY.fetch_or(
            SELDOM_FIRE_PARTICLES,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.inner.bind(system, note);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, system: Option<u64>) {
        TEST_SELDOM_FIRE_DIRTY.fetch_or(
            SELDOM_FIRE_PARTICLES,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.inner.set_for_test(system);
    }
}

/// Rare attached superweapon and Behind-indicator links kept out of line so
/// common units carry a single nullable pointer instead of ~40 bytes.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RareEntityLinks {
    ares_super_weapon: Option<crate::sim::hunter_seeker::AttachedSuper>,
    ares_super_target: Option<(u16, u16)>,
    behind_anim: Option<crate::sim::anim_class::AnimId>,
}

const DEFAULT_RARE_ENTITY_LINKS: RareEntityLinks = RareEntityLinks {
    ares_super_weapon: None,
    ares_super_target: None,
    behind_anim: None,
};

impl crate::util::sparse::SparseDefault for RareEntityLinks {
    fn sparse_default() -> &'static Self {
        &DEFAULT_RARE_ENTITY_LINKS
    }
}

/// Every game object (unit, infantry, building, aircraft) is one `GameEntity`.
/// Core fields are always present; optional subsystems use `Option<T>`. A
/// mechanism's own state is a record its module defines and alone writes
/// (for example `building_art`, `veterancy`); other code reads it through
/// getters and changes it through that module's functions.
///
/// Movement reads the position and locomotor together, then navigation
/// and speed. Keep each group contiguous in the slot array. [`Seldom`]
/// holds data used on events, and optional controllers and rare states
/// share one pointer ([`Attachments`]). After the movement groups, fields
/// go from the widest alignment to the narrowest, so the record carries no
/// padding between them. The snapshot uses [`GameEntityWireRef`]
/// independently of field placement.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[repr(C, align(128))]
pub struct GameEntity {
    // Position and type for spatial queries and movement.
    /// World position in isometric cell coordinates + cached screen position.
    pub position: Position,
    /// The owning house (`TechnoClass+0x21C`), interned.
    /// `TechnoClass::ChangeOwner @ 0x007014A0` moves it; here only the store's
    /// owner-change path does ([`Self::set_owner_from_store`]).
    owner: InternedId,
    /// rules.ini section name (e.g., "HTNK", "E1", "GAPOWR") — interned for zero-cost clones.
    type_ref: InternedId,
    /// Locomotor state — present on every Foot whose type the rules resolve
    /// (Infantry, Unit and Aircraft, whatever its `Speed=`), never on a
    /// Structure.
    pub locomotor: Option<LocomotorState>,

    // Path and applied movement speed.
    /// FootClass-style owner navigation destination state.
    ///
    /// Native `NavCom` is distinct from the active execution path, so this can
    /// remain visible after a DriveTrack segment has cleared.
    #[serde(default)]
    pub navigation: NavigationState,
    /// Live Foot-owned applied speed; survives active locomotor replacement.
    #[serde(default)]
    pub foot_speed: crate::sim::components::FootSpeedState,

    // Eight-byte fields.
    /// Deterministic stable ID — primary key, used for cross-entity references,
    /// replay logs, state hashing, and networking. Never reused.
    stable_id: u64,
    /// The state this object's turn does not read each step, stored apart.
    pub seldom: Box<Seldom>,
    /// Optional controllers, links and rare states, stored apart.
    #[serde(default)]
    attachments: Option<Box<Attachments>>,
    /// Both ends of the tank-bunker reciprocal link, a [`BunkerLinks`] that
    /// `docking::bunker_link` owns.
    ///
    /// [`BunkerLinks`]: crate::sim::docking::bunker_link::BunkerLinks
    #[serde(default)]
    pub bunker: Sparse<crate::sim::docking::bunker_link::BunkerLinks>,
    /// The state only a Building has, a [`BuildingPart`] kept out of line
    /// and only once written: by a Building, or by an Ares spotlight carrier.
    #[serde(default)]
    pub building: Sparse<BuildingPart>,
    /// The Building's animation art: its animation slots, their replay
    /// marks, the damaged-art flag, its storage art, the Stuff flag and the
    /// opening-animation guard. `sim::building_art` owns it. Out of line,
    /// and kept only once written, which only a Building does.
    #[serde(default)]
    pub building_art: Sparse<crate::sim::building_art::BuildingArt>,
    /// The Floating Disc drain link pair ([`credit_income`](crate::sim::credit_income)).
    #[serde(default)]
    pub drain: Sparse<crate::sim::credit_income::Drain>,
    /// Category-specific bytes read by Mission readiness and Aircraft policy.
    /// Placed in the 8-byte group because the boxed Building variant has
    /// pointer alignment.
    pub mission_leaf: MissionLeafState,

    // Four-byte fields.
    /// The object's veterancy: the running accumulator every rank is sampled
    /// from, and the rank last announced. `combat::veterancy` owns it.
    #[serde(default)]
    pub veterancy: crate::sim::combat::veterancy::Veterancy,
    /// The turret heading (the secondary facing), a [`FacingClass`] that
    /// moves only through its own methods. VERA keeps one for a `Turret=yes`
    /// unit and every aircraft: construction installs it
    /// (`world_spawn::construction`) and a Fly order installs it on an
    /// aircraft built without one ([`Self::ensure_fly_secondary_facing`]).
    /// A building aims its primary facing (`EntityStore::body_facing`) instead.
    ///
    /// [`FacingClass`]: crate::sim::movement::FacingClass
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,
    /// Infantry fear/prone runtime. `None` for non-infantry entities.
    #[serde(default)]
    pub(crate) infantry: Option<crate::sim::infantry::InfantryRuntime>,

    // Two-byte fields.
    /// Infantry sprite animation state (sequence + frame + timing).
    pub animation: Option<Animation>,
    /// The crash latch and its sound edge, a [`CrashLatch`] that
    /// `world::crash` owns.
    #[serde(default)]
    pub crash: crate::sim::world::CrashLatch,

    // One-byte fields.
    /// The concrete class: Unit, Infantry, Aircraft or Structure. Fixed at
    /// construction.
    category: EntityCategory,
    /// Whether this actor uses a VXL/HVA model. Construction and live type
    /// changes resolve it from the type's effective art ([`Self::is_voxel`]).
    is_voxel: bool,
    /// A moving unit can retain its current target and check its range
    /// on each turn when Phobos enables KeepTargetOnMove.
    #[serde(default)]
    pub(crate) keep_target_on_move: bool,
    /// Per-instance Deliver.BaseNormal override, not a mutation of its type.
    #[serde(default)]
    unit_delivery_no_base: bool,
    /// Instance stealth grant; sim::cloak_disguise owns its mutations.
    #[serde(default)]
    pub(crate) stealth_ability: StealthAbility,
    /// VERA-only: the entity may name other objects in the fields
    /// `Simulation::entity_expiry_holds` reads than when the pointer-expiry
    /// index last read it ([`NameNote`]). Here, not in `Seldom`: the index
    /// asks it of every entity handed out between two expiries. Transient:
    /// never saved, compared or hashed.
    #[serde(skip)]
    names_unread: NamesUnread,
    /// Compact sound bitmask summarizing whether fire-error fields inside
    /// `Box<Seldom>` may be non-default (0 = guaranteed default). Fits inside
    /// tail padding of the 384 B cache-line-aligned slot. Transient: rebuilt
    /// on wire decode and defaulted conservatively on direct deserialize.
    #[serde(skip, default = "seldom_fire_flags_conservative")]
    seldom_fire_flags: u8,
}

/// The parasite record of an object nothing has linked: no class, no eater,
/// no launch lock and a zeroed paralysis clock.
static UNLINKED_PARASITE: FootParasite = FootParasite::UNLINKED;

/// The flight attitude of an object that has never pitched.
static LEVEL_FLIGHT: FlightAttitude = FlightAttitude::LEVEL;

/// Optional controllers, links and rare states. An object that has none of
/// them needs only a null pointer, including after a save is loaded, and
/// reads each one's default through [`GameEntity`]'s accessors. Each field
/// retains its own writer, and a writer that leaves a default unchanged
/// allocates nothing. The snapshot adapter emits the historical field order.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct Attachments {
    /// Techno+504 and Ares held sparkle. One private counter owner; stock
    /// constructor remains zero and only the Ares EMP producer writes it.
    #[serde(default)]
    emp: Sparse<emp::EmpState>,
    /// Foot's independent tracker Cell, slot-notification Cell and retained
    /// airborne-vector membership. Only the shared Foot air owner writes them.
    /// `None` represents `FootAirState::new(self.stable_id)`.
    #[serde(default)]
    foot_air: Option<Box<foot_air::FootAirState>>,
    /// Optional presentation-only native recoil, owned by voxel_recoil.
    voxel_recoil: Option<Box<voxel_recoil::VoxelRecoil>>,
    /// Rare Ares attached superweapon / target and Behind indicator Anim links.
    #[serde(default)]
    rare_links: Sparse<RareEntityLinks>,
    /// The passenger relation and cargo hold (`TechnoClass+0x114` CargoClass,
    /// `+0x11C` Transporter, `+0x82` InOpenToppedTransport), a
    /// [`PassengerRole`] that `sim::passenger` owns.
    passenger_role: Sparse<PassengerRole>,
    /// The pending entry (`Unit+0x500`), a [`PendingEntry`] that
    /// `docking::building_dock` owns.
    ///
    /// [`PendingEntry`]: crate::sim::docking::building_dock::PendingEntry
    pending_entry: crate::sim::docking::building_dock::PendingEntry,
    /// Derived read cache for the cloak runtime owned by `sim::cloak_disguise`.
    /// Persisted in the snapshot envelope's manager tables, never on the entity wire.
    #[serde(skip)]
    cloak: Option<Box<CloakRuntime>>,
    /// Derived read cache for the reversible mind-control manager.
    /// `ObjectSubstrate::capture_managers` owns the authoritative record.
    #[serde(skip)]
    capture_manager: Option<Box<crate::sim::capture_manager::CaptureManagerState>>,
    /// Derived read cache for the spawn-manager pool carried by a `Spawns=` parent.
    /// `ObjectSubstrate::spawn_managers` owns the authoritative record.
    #[serde(skip)]
    spawn_manager: Option<Box<crate::sim::spawn_manager::SpawnManagerState>>,
    /// The parasite fields: the class a dog, drone or squid owns, the eater
    /// attached to a victim, the launch lock, the reselect memo and the
    /// paralysis clock ([`parasite`](crate::sim::combat::parasite)).
    #[serde(default)]
    parasite: FootParasite,
    /// The Iron Curtain or Force Shield state: the curtain's timer and its
    /// tint stage. `None` until the first curtain; `Some` after it,
    /// nullifying all damage (except healing) while the timer runs
    /// ([`is_invulnerable`]). Applied by superweapon launch handlers;
    /// `superweapon::invulnerability` owns it.
    ///
    /// [`is_invulnerable`]: crate::sim::superweapon::invulnerability::is_invulnerable
    #[serde(default)]
    invulnerability: Option<InvulnerabilityState>,
    /// Psychedelic/chaos runtime, separate from reversible mind control: a
    /// [`BerserkState`] that `combat::receiver_health` owns.
    #[serde(default)]
    berserk: BerserkState,
    /// The approach pitch: zero at construction, written by the Fly approach
    /// and consumed by landing and Aircraft unload. Independent of body
    /// rocking and of the active or suspended locomotor.
    #[serde(default)]
    flight_attitude: FlightAttitude,
    /// The retained sinking lifetime and the sound edge the previous turn
    /// saw. `world::sinking` owns its changes; it is independent of the
    /// crash latch.
    #[serde(default)]
    sinking: SinkingState,
    /// Object-level fall state, shared by Paradrop and DropAsBomb.
    #[serde(default)]
    fall: Sparse<ObjectFallState>,
    /// The Magnetron lift's latches and links, a [`LocomotorLift`] that
    /// `locomotor_lift` owns.
    #[serde(default)]
    lift: Sparse<LocomotorLift>,
    /// Gattling stage, value and report latch, owned by `combat::gattling`.
    #[serde(default)]
    gattling: Sparse<GattlingState>,
    /// The retained map tunnel byte, cursor and target. Drawing and radio
    /// test presence. [`GameEntity::active_tube`] applies the signed
    /// movement gate. `movement::tube_movement` owns the payload.
    #[serde(default)]
    low_bridge_tube_state: Option<Box<LowBridgeTubeMovementState>>,
    /// The chrono weapon's link and the erase chain aimed at this object,
    /// written only by `temporal`.
    #[serde(default)]
    temporal: Sparse<TemporalState>,
    /// The damage-fire transition cache and its eight animation slots, a
    /// [`DamageFires`] that `sim::anim_class` owns. Kept only once written,
    /// which only a Building does.
    #[serde(default)]
    damage_fires: Sparse<DamageFires>,
    /// Optional body-rocking state only. Drive/Ship slope transitions belong
    /// to their typed locomotor payloads. This defaults to `None` and becomes
    /// present only when an explicit body-rocking producer activates it.
    #[serde(default)]
    rocking: Option<Box<RockingState>>,
}

impl GameEntity {
    /// Whether this entity carries any out-of-line [`Attachments`] storage.
    /// When `false`, every attachment-backed state (sinking, invulnerability,
    /// parasite, berserk, cloak, passenger role, lift, temporal, gattling, EMP,
    /// fall, spawn manager) is guaranteed to hold its default value.
    #[inline]
    pub(crate) const fn has_attachments(&self) -> bool {
        self.attachments.is_some()
    }

    #[inline]
    fn attachments(&self) -> &Attachments {
        static EMPTY: std::sync::LazyLock<Attachments> =
            std::sync::LazyLock::new(Attachments::default);
        self.attachments.as_deref().unwrap_or_else(|| &EMPTY)
    }

    #[inline]
    fn attachments_mut(&mut self) -> &mut Attachments {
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
        match self.attachments.as_deref() {
            Some(fields) => &fields.parasite,
            None => &UNLINKED_PARASITE,
        }
    }

    #[inline]
    pub fn parasite_mut(&mut self) -> &mut FootParasite {
        &mut self.attachments_mut().parasite
    }

    #[inline]
    pub fn parasite_if_stored_mut(&mut self) -> Option<&mut FootParasite> {
        self.attachments.as_deref_mut().map(|fields| &mut fields.parasite)
    }

    /// The class this object owns as a parasite, if any. An object without
    /// attachments owns none, so this never allocates.
    #[inline]
    pub fn parasite_class_mut(&mut self) -> Option<&mut ParasiteState> {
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
    pub fn invulnerability_mut(&mut self) -> Option<&mut InvulnerabilityState> {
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
        self.attachments
            .as_deref()
            .map_or(BerserkState::CALM, |fields| fields.berserk)
    }

    #[inline]
    pub fn berserk_mut(&mut self) -> &mut BerserkState {
        &mut self.attachments_mut().berserk
    }

    #[inline]
    pub fn berserk_if_stored_mut(&mut self) -> Option<&mut BerserkState> {
        self.attachments.as_deref_mut().map(|fields| &mut fields.berserk)
    }

    /// The approach pitch.
    #[inline]
    pub(crate) fn flight_attitude(&self) -> &FlightAttitude {
        match self.attachments.as_deref() {
            Some(fields) => &fields.flight_attitude,
            None => &LEVEL_FLIGHT,
        }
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

    /// The sinking lifetime and its sound edge.
    #[inline]
    pub fn sinking(&self) -> SinkingState {
        self.attachments
            .as_deref()
            .map_or(SinkingState::AFLOAT, |fields| fields.sinking)
    }

    #[inline]
    pub fn sinking_mut(&mut self) -> &mut SinkingState {
        &mut self.attachments_mut().sinking
    }

    #[inline]
    pub fn sinking_if_stored_mut(&mut self) -> Option<&mut SinkingState> {
        self.attachments.as_deref_mut().map(|fields| &mut fields.sinking)
    }

    /// The object-level fall state.
    #[inline]
    fn fall(&self) -> &ObjectFallState {
        match self.attachments.as_deref() {
            Some(fields) => &*fields.fall,
            None => ObjectFallState::sparse_default(),
        }
    }

    #[inline]
    fn fall_mut(&mut self) -> &mut ObjectFallState {
        &mut *self.attachments_mut().fall
    }

    /// The Magnetron lift's latches and links.
    #[inline]
    pub fn lift(&self) -> &LocomotorLift {
        match self.attachments.as_deref() {
            Some(fields) => &*fields.lift,
            None => LocomotorLift::sparse_default(),
        }
    }

    #[inline]
    pub fn lift_is_stored(&self) -> bool {
        self.attachments
            .as_deref()
            .is_some_and(|fields| fields.lift.is_stored())
    }

    #[inline]
    pub fn lift_mut(&mut self) -> &mut LocomotorLift {
        &mut *self.attachments_mut().lift
    }

    #[inline]
    pub fn lift_if_stored_mut(&mut self) -> Option<&mut LocomotorLift> {
        let fields = self.attachments.as_deref_mut()?;
        if fields.lift.is_stored() {
            Some(&mut *fields.lift)
        } else {
            None
        }
    }

    /// The Gattling stage, value and report latch.
    #[inline]
    pub fn gattling(&self) -> &GattlingState {
        match self.attachments.as_deref() {
            Some(fields) => &*fields.gattling,
            None => GattlingState::sparse_default(),
        }
    }

    #[inline]
    pub fn gattling_is_stored(&self) -> bool {
        self.attachments
            .as_deref()
            .is_some_and(|fields| fields.gattling.is_stored())
    }

    #[inline]
    pub fn gattling_mut(&mut self) -> &mut GattlingState {
        &mut *self.attachments_mut().gattling
    }

    #[inline]
    pub fn gattling_if_stored_mut(&mut self) -> Option<&mut GattlingState> {
        let fields = self.attachments.as_deref_mut()?;
        if fields.gattling.is_stored() {
            Some(&mut *fields.gattling)
        } else {
            None
        }
    }

    /// Store the Gattling state, in place once it has storage. The default
    /// stores nothing, and frees any storage the state had.
    pub fn set_gattling(&mut self, state: GattlingState) {
        let default = state == *GattlingState::sparse_default();
        if !default && let Some(stored) = self.gattling_if_stored_mut() {
            *stored = state;
        } else if self.attachments.is_some() || !default {
            self.attachments_mut().gattling = Sparse::from_value(state);
        }
    }

    /// The retained tunnel state, while the object is in a tunnel.
    #[inline]
    pub fn low_bridge_tube_state(&self) -> Option<&LowBridgeTubeMovementState> {
        self.attachments.as_deref()?.low_bridge_tube_state.as_deref()
    }

    #[inline]
    pub fn low_bridge_tube_state_mut(&mut self) -> Option<&mut LowBridgeTubeMovementState> {
        self.attachments
            .as_deref_mut()?
            .low_bridge_tube_state
            .as_deref_mut()
    }

    /// Enter or leave a tunnel. Leaving one without attachments allocates
    /// nothing.
    pub fn set_low_bridge_tube_state(&mut self, state: Option<LowBridgeTubeMovementState>) {
        match state {
            Some(state) => {
                self.attachments_mut().low_bridge_tube_state = Some(Box::new(state));
            }
            None => {
                self.take_low_bridge_tube_state();
            }
        }
    }

    pub fn take_low_bridge_tube_state(&mut self) -> Option<LowBridgeTubeMovementState> {
        self.attachments
            .as_deref_mut()?
            .low_bridge_tube_state
            .take()
            .map(|state| *state)
    }

    /// The chrono weapon's link and the erase chain aimed at this object.
    #[inline]
    pub fn temporal(&self) -> &TemporalState {
        match self.attachments.as_deref() {
            Some(fields) => &*fields.temporal,
            None => TemporalState::sparse_default(),
        }
    }

    #[inline]
    pub fn temporal_is_stored(&self) -> bool {
        self.attachments
            .as_deref()
            .is_some_and(|fields| fields.temporal.is_stored())
    }

    #[inline]
    pub fn temporal_mut(&mut self) -> &mut TemporalState {
        &mut *self.attachments_mut().temporal
    }

    #[inline]
    pub fn temporal_if_stored_mut(&mut self) -> Option<&mut TemporalState> {
        let fields = self.attachments.as_deref_mut()?;
        if fields.temporal.is_stored() {
            Some(&mut *fields.temporal)
        } else {
            None
        }
    }

    /// Store the temporal state. The default stores nothing, and frees any
    /// storage the state had.
    pub fn set_temporal(&mut self, state: TemporalState) {
        if self.attachments.is_some() || state != *TemporalState::sparse_default() {
            self.attachments_mut().temporal = Sparse::from_value(state);
        }
    }

    /// The damage-fire transition cache and its animation slots.
    #[inline]
    pub(crate) fn damage_fires(&self) -> &DamageFires {
        match self.attachments.as_deref() {
            Some(fields) => &*fields.damage_fires,
            None => DamageFires::sparse_default(),
        }
    }

    #[inline]
    pub(crate) fn damage_fires_is_stored(&self) -> bool {
        self.attachments
            .as_deref()
            .is_some_and(|fields| fields.damage_fires.is_stored())
    }

    #[inline]
    pub(crate) fn damage_fires_mut(&mut self) -> &mut DamageFires {
        &mut *self.attachments_mut().damage_fires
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
        match state {
            Some(state) => self.attachments_mut().rocking = Some(Box::new(state)),
            None => {
                self.take_rocking();
            }
        }
    }

    pub fn take_rocking(&mut self) -> Option<RockingState> {
        self.attachments
            .as_deref_mut()?
            .rocking
            .take()
            .map(|state| *state)
    }

    /// Lend the rocking slot to a writer that may create the state. The slot
    /// is taken out and put back, so a writer that declines leaves an object
    /// without attachments as it was.
    pub(crate) fn with_rocking_slot<R>(
        &mut self,
        write: impl FnOnce(&mut Option<Box<RockingState>>) -> R,
    ) -> R {
        let mut slot = self
            .attachments
            .as_deref_mut()
            .and_then(|fields| fields.rocking.take());
        let result = write(&mut slot);
        if slot.is_some() || self.attachments.is_some() {
            self.attachments_mut().rocking = slot;
        }
        result
    }
}

/// The `BuildingClass` state. A [`Sparse`] in [`GameEntity::building`] holds
/// it, so a unit's record carries one empty pointer and a Building reaches its
/// own state through that pointer. An unwritten part reads as its default,
/// which is what a unit holds; the one exception is the light an Ares
/// spotlight carrier keeps in `building_light`. Each field keeps its owning
/// module and visibility. Write a field only when its value changes, so a
/// unit's part stays unwritten.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingPart {
    /// Building+6F4, constructor43B9B5 null; startup68C1B5 assigns a type
    /// pointer and Load453FB0 swizzles it. Stock capture never rerolls the
    /// reward; Ares's Place roll also writes it (`sim::secret_lab`).
    secret_lab_fallback: Option<(crate::rules::object_type::ObjectCategory, InternedId)>,
    /// Building-owned upgrade count and installed type identities. Original
    /// 4409E2 consumes the temporary Building and retains only its type here.
    #[serde(default)]
    building_upgrades: crate::sim::building_upgrades::BuildingUpgrades,
    /// Building43FB20 operational edge and Techno6FB170/6FB470 deposit latch.
    pub(crate) gap_generator: crate::sim::world::GapGeneratorRuntime,
    /// A building's repair byte (`BuildingClass+0x6E8`), a [`RepairByte`]
    /// that `production::production_repair` owns.
    ///
    /// [`RepairByte`]: crate::sim::production::RepairByte
    pub repairing: crate::sim::production::RepairByte,
    /// A building's delayed fire: a delayed shot, or a Prism support beam. A
    /// [`BuildingDelayedFire`] that `techno_ai::building_missions` owns.
    ///
    /// [`BuildingDelayedFire`]: crate::sim::world::BuildingDelayedFire
    #[serde(default)]
    pub pending_building_fire: crate::sim::world::BuildingDelayedFire,
    /// Phobos `Grinding.Weapon`'s ROF stamp and accumulated refunds, owned by
    /// [`crate::sim::building_entry`].
    #[serde(default)]
    pub(crate) grinding_weapon: crate::sim::building_entry::GrindingWeaponState,
    /// The Prism master's recruited supporters (`BuildingClass+0x664`), a
    /// [`PrismSupport`] that `techno_ai::building_missions` owns.
    ///
    /// [`PrismSupport`]: crate::sim::world::PrismSupport
    #[serde(default)]
    pub prism_support_count: crate::sim::world::PrismSupport,
    /// Sole native Building+534/+538 body state; construction/sale use the
    /// existing private StageClass and MissionLeaf ready byte.
    building_body: Option<crate::sim::building_construction::BuildingBody>,
    /// Building `+0x544`, a [`PowerHealthSample`] that `sim::power_system`
    /// owns; a Building's alone is live.
    ///
    /// [`PowerHealthSample`]: crate::sim::power_system::PowerHealthSample
    building_power_health_sample: crate::sim::power_system::PowerHealthSample,
    /// Sale route metadata, never a second mission, ready byte or timer.
    building_sale: Option<crate::sim::building_construction::BuildingDown>,
    /// The wait before the building's computer factory tries its finished
    /// object again, an [`AiPlacementTimer`] that `production::factory_ai`
    /// owns.
    ///
    /// [`AiPlacementTimer`]: crate::sim::production::AiPlacementTimer
    #[serde(default)]
    pub(crate) ai_placement_timer: crate::sim::production::AiPlacementTimer,
    /// Independent Building+660, owned by sim::building_power.
    #[serde(default)]
    pub(crate) building_online: crate::sim::building_power::BuildingOnline,
    /// Building+66C charger pointers and +661 weapon latch, owned by
    /// `sim::tesla_charging` independently of House power accounting.
    #[serde(default)]
    pub(crate) tesla_charge: crate::sim::tesla_charging::BuildingCharge,
    /// The last operational sample (`BuildingClass+0x6C8`), a
    /// [`LastOperational`] that `world::gap_generator` owns.
    ///
    /// [`LastOperational`]: crate::sim::world::LastOperational
    #[serde(default)]
    pub building_last_operational: crate::sim::world::LastOperational,
    /// Building+53C, a signed index: constructor43B783 starts at zero,
    /// InitManagers442C5C installs the owner's Country index, and damage44298B
    /// records an attacker's House index. Sale44A1EF writes -1 before its
    /// live callbacks; RecordKill70304D/7033C3 then suppress BuildingsLost.
    building_loss_index: i32,
    /// A `PowersUnit=` building's share in its house's powered centers
    /// (`BuildingClass+0x662`), a [`PoweredCenter`] that `sim::powered_unit`
    /// owns.
    ///
    /// [`PoweredCenter`]: crate::sim::powered_unit::PoweredCenter
    #[serde(default)]
    pub(crate) building_powered_center: crate::sim::powered_unit::PoweredCenter,
    /// HasEngineer (`BuildingClass+0x6CC`), a [`HasEngineer`] that
    /// `sim::building_art` owns.
    ///
    /// [`HasEngineer`]: crate::sim::building_art::HasEngineer
    #[serde(default)]
    pub(crate) building_has_engineer: crate::sim::building_art::HasEngineer,
    /// The `HasSpotlight=` fact and the owned BuildingLight, a
    /// [`BuildingLight`] that `world::lifecycle` owns.
    ///
    /// [`BuildingLight`]: crate::sim::world::BuildingLight
    #[serde(default)]
    pub(crate) building_light: crate::sim::world::BuildingLight,
    /// The `NaturalParticleSystem=` link (`TechnoClass+0x30C`, written only
    /// by BuildingClass code): Unlimbo and the cloak's fade-in build it
    /// ([`Simulation::construct_natural_particle_system`]), the fade-out
    /// deletes it, and a yellow hit slows it.
    ///
    /// [`Simulation::construct_natural_particle_system`]: crate::sim::world::Simulation::construct_natural_particle_system
    #[serde(default)]
    pub(crate) natural_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// The destroy-smoke link (`TechnoClass+0x320`) DestructionEffects
    /// fills once (`0x00441EF6`); nothing else reads it.
    #[serde(default)]
    pub(crate) destroy_smoke_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,
    /// Shared Building C4/PostMortem detonation latch: the marker `+0x6DF`
    /// with its C4Timer (`+0x528`) and C4AppliedBy (`+0x540`). The C4 plant
    /// (`sim::c4_plant`) owns one producer; qualifying delayed-death receiver
    /// results own the other. The Building LogicVector visit consumes expiry
    /// synchronously (`Simulation::tick_pending_building_detonation`) and
    /// keeps the marker, except a bridge repair hut's, which clears it.
    /// IronCurtain/ForceShield entry cancels it. A [`C4Detonation`] that
    /// `sim::c4_plant` owns.
    ///
    /// [`C4Detonation`]: crate::sim::c4_plant::C4Detonation
    #[serde(default)]
    pub(crate) pending_c4_detonation: crate::sim::c4_plant::C4Detonation,
    /// A building's HasBeenCaptured byte (`BuildingClass+0x6E3`), a
    /// [`HasBeenCaptured`] that `crew_survival` owns.
    ///
    /// [`HasBeenCaptured`]: crate::sim::crew_survival::HasBeenCaptured
    #[serde(default)]
    pub(crate) has_been_captured: crate::sim::crew_survival::HasBeenCaptured,
    /// A building's NoSurvivor byte (`BuildingClass+0x6E0`), a
    /// [`NoSurvivor`] that `crew_survival` owns.
    ///
    /// [`NoSurvivor`]: crate::sim::crew_survival::NoSurvivor
    #[serde(default)]
    pub(crate) no_survivor: crate::sim::crew_survival::NoSurvivor,
    /// Runtime state for `Gate=yes` building passability.
    ///
    /// Native gate passability4525F0 accepts only mission `0x18` plus stable-open helper
    /// state. Opening and closing gates are still blockers for the same check.
    #[serde(default)]
    pub(crate) building_gate: Option<BuildingGateRuntime>,
    /// Tank-bunker install state machine. `Some` on `Bunker=yes` buildings from
    /// spawn (state `Idle` when empty); its presence marks the entity as a tank
    /// bunker. Drives entry admission → install.
    #[serde(default)]
    pub bunker_runtime: Option<crate::sim::docking::bunker_install::BunkerRuntime>,
}

impl crate::util::sparse::SparseDefault for BuildingPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingPart> =
            std::sync::LazyLock::new(BuildingPart::default);
        &DEFAULT
    }
}

/// The part of an object's record its own turn does not read each step:
/// state read on orders, on events, by other objects or when drawing. It is
/// stored apart from [`GameEntity`], so a turn's walk of the main part stays
/// small. Code reaches a field here through the named part, as
/// `entity.seldom.field`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Seldom {
    /// Bounded optional observations; absent from saves and normal builds.
    #[cfg(feature = "debug-tools")]
    #[serde(skip)]
    pub(crate) debug_log: Option<crate::sim::debug_event_log::DebugEventLog>,
    /// Shared Techno+350 door, serialized in its historical `"GameEntity"`
    /// wire slot via [`wire::GameEntityWireRef`]/[`wire::GameEntityWire`].
    #[serde(skip)]
    door: crate::sim::door::DoorClass,
    /// AbstractClass+10, assigned by the concrete constructor after the base
    /// Techno Scenario word (Unit735454 / Building43BA15). May wrap or duplicate;
    /// stable handles remain the reference and storage authority.
    native_unique_id: i32,
    /// Techno+3D0: TechnoClass::Constructor `0x006F2B40` clears it at
    /// `0x006F2F3D`; UnitClass::Mission_Harvest `0x0073E5E0` sets/clears it at
    /// `0x0073E8FA`/`0x0073E925`, and the repair depot reads it at
    /// `0x0044C4BC`. This belongs to common Techno state, not the optional
    /// `Miner`, because owner changes retain it and the depot consumes it.
    #[serde(default)]
    useless: bool,
    /// Techno+300: constructor6F2EA4 initializes zero. Factory StartProduction
    /// 4C9DED retains its owner's Cost_Of quote; Grand_Opening446AF2 consumes
    /// it independently of remaining debt and later House discounts (gamemd).
    production_start_price: i32,
    /// Phobos AttachEffect instances and their derived stat fold, owned by
    /// `sim::attach_effect`, kept out of line in one sparse allocation until
    /// an object carries an effect. Saves serialize only the instance list.
    #[serde(default)]
    phobos_attach_effects: Sparse<PhobosAttachEffectState>,
    /// Kratos `AttachEffectTypes` instances, delay timers and status cache.
    #[serde(default)]
    kratos_attach_effects: Sparse<crate::sim::kratos_attach_effect::KratosAeState>,
    /// Derived stats and counts rebuilt by the Wasm modifier store; `None`
    /// without modifiers. Not saved or hashed.
    #[serde(skip)]
    module_modifiers: Option<Box<crate::sim::ext_modules::modifiers::ModifierTerms>>,
    /// Phobos ShieldClass state: shield points and their recovery timers.
    /// Boxed: few objects have a shield, and a box saves as its contents.
    #[serde(default)]
    pub(super) shield: Option<Box<crate::sim::shield::ShieldState>>,
    /// Phobos `TechnoExt::AutoDeathTimer` (`Ext/Techno/Body.h:43`), a
    /// `CDTimerClass` whose constructor leaves StartTime -1 / TimeLeft 0.
    /// `sim::auto_death` starts it with `AutoDeath.AfterDelay=`;
    /// `FootExt::UpdateTypeData` stops it when the new type has no timed
    /// AutoDeath. `start_frame() == PAUSED_START_FRAME` is `HasStarted() ==
    /// false`.
    #[serde(default)]
    pub(crate) auto_death_timer: crate::sim::timer::CdTimer,
    /// Phobos `TechnoExt::ShouldBeDead` (`Ext/Techno/Body.h`): set by the
    /// owner-change hook (`0x7015C9`) and consumed by
    /// `CheckDeathConditions`, which kills on it first
    /// (`Ext/Techno/Body.Update.cpp:159-163`).
    #[serde(default)]
    pub(crate) should_be_dead: crate::sim::auto_death::ShouldBeDead,
    /// Phobos `TechnoExt::PassengerDeletionTimer` (`Ext/Techno/Body.h:40`),
    /// started by `TechnoExt::EatPassengers` (`Ext/Techno/Body.Update.cpp:261`)
    /// and stopped by `FootExt::UpdateTypeData` when the new type configures no
    /// positive rate.
    #[serde(default)]
    pub(crate) passenger_deletion_timer: crate::sim::timer::CdTimer,
    /// Phobos `FootExt::IsOwnerChangeFromRevertOnExit`
    /// (`Ext/Foot/Body.h:27`), held `true` only across the exit revert's own
    /// owner change; FootExt does not serialize it
    /// (`Ext/Foot/Body.cpp:952`). The AutoDeath owner-change hook reads it
    /// (`Ext/House/Hooks.cpp:225`).
    #[serde(default)]
    pub(crate) phobos_revert_on_exit_latch: crate::sim::auto_death::RevertOnExitLatch,
    /// Low word of the one raw Scenario RNG draw performed by the active-retail
    /// `TechnoClass` constructor (`0x006F3254`, stored at native `+0x3C8`).
    /// Later report-selection consumers read this persistent value; placement
    /// failure never refunds the draw.
    techno_ctor_random_word: u16,
    /// gamemd.exe TechnoClass::Constructor @0x006F2B40 stores -1 at6F2D0F.
    /// One signed +214 owner for scenario recruitment and, outside network
    /// games, local control groups (`local_control_group` holds a network
    /// game's). Team removal, Limbo and ChangeOwner preserve it; raw Save70C250 and
    /// Load70BF50 retain it with the rest of the concrete object body.
    object_group: i32,
    /// VERA network adaptation: a network game's group key (TeamAssign731060)
    /// writes the local player's slot here, not +214. Natively that store is
    /// local to one client, so +214 would split Recruit6EAA90,
    /// WakeupGroup6E03B0 and the state hash between peers. Every +214 write
    /// replaces it. Not saved: a network match refuses saved-game loads.
    #[serde(skip)]
    local_control_group: Option<i32>,
    /// The client-relative discovery bytes (`+0x41A..+0x41C`), a
    /// [`TechnoDiscoveryHistory`] that `world::lifecycle` owns.
    ///
    /// [`TechnoDiscoveryHistory`]: crate::sim::world::TechnoDiscoveryHistory
    pub discovery: crate::sim::world::TechnoDiscoveryHistory,
    /// The barrel elevation, `TechnoClass+0x370`, the first of the three
    /// FacingClasses (the body is `+0x388`, the turret `+0x3A0`,
    /// [`Self::barrel_facing`]). The TechnoClass constructor builds it at 0
    /// turning at rate 3 (`0x006F2EDE..0x006F2EE6`, `0x004C91E0`), and
    /// [`Self::unlimbo_barrel_elevation`] levels and aims it. `UnitClass::DrawVoxelBody`
    /// pitches the barrel voxel by it (`0x0073BB77..0x0073BBAC`); nothing in
    /// a unit's simulation reads it.
    ///
    /// Mission_Missile's EMP cannon `Set`s (`0x0044CE1D`, `0x0044CEE2`,
    /// `0x0044CF7A`) and their reader are [`Self::set_barrel_elevation`]'s.
    /// The other building writers (the constructor's `Set`s at `0x0043BA5E`
    /// and `0x0043BACB`, Sell's `Set_Current` at `0x0044A08C`, an MCV
    /// deploy's `Set_Current` at `0x00739827`) are not ported.
    barrel_elevation: crate::sim::movement::FacingClass,
    /// UnitClass+6C8. The constructor clears this next-Unit reference at
    /// 7353EC; the map reader74368C, ChangeOwner7463A0 and Find_Path4D3920
    /// share it with the accelerating Drive/Ship speed hand-off (4B1218 /
    /// 6A08E0) and IsTrain Stop_Moving (4AFE4D / 69F55D).
    unit_follower: Option<u64>,
    /// UnitClass+6D0, constructed false at7353F8. This retained byte is
    /// independent of incoming links: PointerExpired7446E0 clears only the
    /// reference, and ChangeOwner7463A0 writes the byte separately (gamemd).
    is_unit_follower: bool,
    /// The Techno constructor's House argument, retained at +0x14C
    /// (`0x006F322B..0x006F3241`). ChangeOwner never replaces it; Building's
    /// capture-sale tail compares it with the current owner (4492EF).
    /// Houses remain registered for the scenario's lifetime.
    initial_owner: InternedId,
    /// Facts the object's type fixes (its foundation and a building's base
    /// and cell-list inputs), a [`TypeFacts`] that construction stamps.
    ///
    /// [`TypeFacts`]: crate::sim::world::TypeFacts
    pub type_facts: crate::sim::world::TypeFacts,
    /// The armor and firepower crate multipliers (`Techno+0x158`, `+0x160`),
    /// a [`CrateMultipliers`] that the crate arms own, kept out of line until
    /// an object first takes a crate.
    ///
    /// [`CrateMultipliers`]: crate::sim::crates::CrateMultipliers
    #[serde(default)]
    pub(crate) crate_multipliers: Sparse<crate::sim::crates::CrateMultipliers>,
    /// The type facts the house counts and the score test (`DontScore=` and
    /// the rest), a [`TrackingFacts`](crate::sim::house_tracking::TrackingFacts)
    /// that construction stamps.
    #[serde(default)]
    tracking_facts: crate::sim::house_tracking::TrackingFacts,
    /// Native infantry total-count latches (`Techno+0x438/+0x439`), owned by
    /// `sim::house_tracking`. The constructor starts both clear; Add_Tracking
    /// sets the once-counted latch when it adds House+0x2F4.
    #[serde(default)]
    house_tracking_latches: crate::sim::house_tracking::InfantryTrackingLatches,
    /// Phobos placement history, written only by the house-tracking owner.
    #[serde(default)]
    pub(crate) phobos_placement: crate::sim::house_tracking::PhobosPlacement,
    /// Phobos `TechnoExt::WHAnimRemainingCreationInterval`: shared by every
    /// interval-bearing warhead this Techno fires. Saved with the object so a
    /// load resumes the remaining gate count as Phobos does.
    #[serde(default)]
    pub(crate) wh_anim_remaining_creation_interval:
        crate::sim::warhead_anim::TechnoWarheadAnimInterval,
    /// The raw signed type `Sight=`, a [`SightFacts`] that
    /// `sim::vision` owns.
    ///
    /// [`SightFacts`]: crate::sim::vision::SightFacts
    pub(crate) sight: crate::sim::vision::SightFacts,
    /// Foot65C/664 high-flying sight refresh timer, virtualized per viewer.
    /// Independent of the retained sight-admission latch and stored footprint.
    pub(crate) sight_refresh_timers: crate::sim::vision::SightRefreshTimers,
    // --- Bool markers (were zero-size ECS components) ---
    /// IsSelected (`ObjectClass+0x83`), a [`Selection`] that the Select and
    /// Deselect owners (`world::world_commands`) write.
    ///
    /// [`Selection`]: crate::sim::world::Selection
    pub selection: crate::sim::world::Selection,
    /// IsInLogic (`ObjectClass+0x98`), a [`LogicMembership`] that
    /// `world::logic_vector` owns. Not saved: a load rebuilds it from the saved
    /// vector order.
    ///
    /// [`LogicMembership`]: crate::sim::world::LogicMembership
    #[serde(skip)]
    pub in_logic_vector: crate::sim::world::LogicMembership,
    /// Techno `+0x3D4`, a [`MissionOnly`] that `sim::aircraft` owns.
    ///
    /// [`MissionOnly`]: crate::sim::aircraft::MissionOnly
    #[serde(default)]
    pub mission_only: crate::sim::aircraft::MissionOnly,
    /// Foot `+0x424` IsOnCarryall, an [`OnCarryall`] that
    /// `sim::aircraft::carryall` owns.
    ///
    /// [`OnCarryall`]: crate::sim::aircraft::carryall::OnCarryall
    #[serde(default)]
    pub(crate) on_carryall: crate::sim::aircraft::carryall::OnCarryall,
    /// The type facts the removal paths read (Limbo's dirty-rect branch and
    /// `Occupier=`), a [`RemovalFacts`] that `world::lifecycle` owns.
    ///
    /// [`RemovalFacts`]: crate::sim::world::RemovalFacts
    #[serde(default)]
    pub(crate) removal_facts: crate::sim::world::RemovalFacts,
    /// The kill credit and the closed-record guard, a [`KillRecord`] that
    /// `combat::record_kill` owns.
    ///
    /// [`KillRecord`]: crate::sim::combat::KillRecord
    #[serde(default)]
    pub(crate) kill_record: crate::sim::combat::KillRecord,
    /// Techno's runtime accepted candidate/score pairs and fired history.
    /// The private owner writes them; normal native-like Load clears them.
    #[serde(default)]
    distributed_fire: Sparse<distributed_fire::DistributedFireState>,

    /// Foot+5DC, retained across mission changes and swizzled by native Load.
    #[serde(default)]
    pub(crate) patrol_post: crate::sim::world::PatrolPost,
    /// The drop's and the Chrono Warp's kill credit (Techno `+0x427`,
    /// `+0x428`, `+0x42C`), a [`DropCredit`] that `locomotor_lift` owns.
    ///
    /// [`DropCredit`]: crate::sim::locomotor_lift::DropCredit
    #[serde(default)]
    pub(crate) drop_credit: crate::sim::locomotor_lift::DropCredit,
    /// Techno+0x1F8, a [`SetterForceReassign`] that `movement::track_path`
    /// owns.
    ///
    /// [`SetterForceReassign`]: crate::sim::movement::SetterForceReassign
    #[serde(default)]
    pub(crate) setter_force_reassign: crate::sim::movement::SetterForceReassign,
    /// Techno+0x284, a [`ChronoWarpDelay`] that `movement::teleport_movement`
    /// owns.
    ///
    /// [`ChronoWarpDelay`]: crate::sim::movement::teleport_movement::ChronoWarpDelay
    #[serde(default)]
    pub(crate) chrono_warp_delay: crate::sim::movement::teleport_movement::ChronoWarpDelay,
    /// Phobos `FootExt::LastWarpInDelay`: the extra frames a Chronosphere
    /// warp-in keeps the object frozen after its state machine ends
    /// (`0x719BD9`), a [`WarpInExtraDelay`] that `movement::teleport_chrono`
    /// owns.
    ///
    /// [`WarpInExtraDelay`]: crate::sim::movement::teleport_movement::WarpInExtraDelay
    #[serde(default)]
    pub(crate) warp_in_extra_delay: crate::sim::movement::teleport_movement::WarpInExtraDelay,
    /// The current weapon and turret (`TechnoClass+0x138`, `+0x124`) and the
    /// charge turret's saved rearm (`+0x2F8`), a [`TurretSelection`] that
    /// `game_entity::gunner` owns.
    ///
    /// [`TurretSelection`]: gunner::TurretSelection
    turret_selection: gunner::TurretSelection,
    /// RadioClass-style live contacts for this entity, stored as stable IDs.
    /// Used by runtime building-entry/pathing exceptions such as contacted
    /// war factory exits and refinery dock entry. Kept per mover; a building
    /// being contacted does not globally relax passability for unrelated units.
    /// `sim::radio` owns the slots (`RadioClass+0xE4`/`+0xE8`).
    #[serde(default)]
    pub radio_contacts: Sparse<Contacts>,
    /// The tether latch (`TechnoClass+0x418`), a [`Tether`] that `sim::radio`
    /// owns. Read through `Deref`; mutate through [`GameEntity`].
    ///
    /// [`Tether`]: crate::sim::radio::Tether
    #[serde(default)]
    pub tether: TetherSlot,
    /// The computer's sale and repair inputs (`TechnoClass+0x3D1`,
    /// `BuildingClass+0x6DC`, `+0x6CB`), an [`AiSellRepair`] that
    /// `production::production_repair` owns.
    ///
    /// [`AiSellRepair`]: crate::sim::production::AiSellRepair
    #[serde(default)]
    pub(crate) ai_sell_repair: crate::sim::production::AiSellRepair,
    /// Techno `+0x4F8`, a [`DeployVoiceSuppression`] that
    /// `world::selection_voice` owns.
    ///
    /// [`DeployVoiceSuppression`]: crate::sim::world::DeployVoiceSuppression
    #[serde(default)]
    pub suppress_deploy_voice: crate::sim::world::DeployVoiceSuppression,
    // Preserve the released file position. Only the hot row owns a timer.
    #[serde(default, rename = "rearm_timer")]
    wire_rearm: save_order::RearmSlot,
    /// The radar combat flash countdown (`TechnoClass+0x174`). The
    /// constructor starts it at the current frame with no duration
    /// (`0x006F2C1C..0x006F2C28`); ReceiveDamage restarts it with
    /// `[General] RadarCombatFlashTime=` (`0x00701FA6..0x00701FC8`). Only the
    /// radar reads it, so the world hash leaves it out.
    #[serde(default)]
    pub radar_combat_flash: crate::sim::timer::CdTimer,
    /// Techno+3B8 burst and +43C radial launch indices, owned by
    /// `combat::burst`. Only the burst index resets on a null target.
    #[serde(default)]
    pub(crate) weapon_burst: crate::sim::combat::burst::WeaponBurst,
    /// Foot+68E automatic charging-target intent, owned by `sim::tesla_charging`.
    #[serde(default)]
    pub(crate) tesla_charger: crate::sim::tesla_charging::TeslaCharger,
    /// Runtime-only Foot bridge mismatch latch (`FootClass+0x68b` in YR).
    #[serde(default)]
    pub(crate) runtime_bridge_transition:
        crate::sim::movement::movement_bridge::RuntimeBridgeTransitionState,
    /// The slave side of `SlaveManagerClass`: the master whose manager holds
    /// this slave (`TechnoClass+0x2DC`), and the Storage (`+0x33C`) of any
    /// object without a `miner`, written only by `sim::slave_manager`.
    /// Read through `Deref`; mutate through [`GameEntity`].
    #[serde(default)]
    pub slave: SlaveSlot,
    /// The Foot's MegaMission order, the attack-move (`FootClass +0x5C4..+0x5D1`),
    /// owned by `sim::mission::mega_mission`.
    #[serde(default)]
    pub(crate) mega_mission: crate::sim::mission::mega_mission::MegaMission,
    /// Core disguise identity, timestamp, and reveal tuple, owned by
    /// `cloak_disguise`.
    #[serde(default)]
    pub disguise: Option<DisguiseRuntime>,
    /// A spawned child's SpawnOwner (`TechnoClass+0x2D4`), a [`SpawnOwner`]
    /// that `spawn_manager` owns.
    ///
    /// [`SpawnOwner`]: crate::sim::spawn_manager::SpawnOwner
    #[serde(default)]
    pub spawn_owner_id: crate::sim::spawn_manager::SpawnOwner,
    /// Techno+294 owned manager or borrowed plane/building link; Airstrike
    /// owns both the relationship and its cancellation/removal lifecycle.
    #[serde(default)]
    pub airstrike: Sparse<crate::sim::airstrike::AirstrikeState>,
    /// The victim side of mind control (`TechnoClass+0x2C0` MindControlledBy,
    /// `+0x2C8` the ring anim), written only by `capture_manager`.
    #[serde(default)]
    pub mind_control: crate::sim::capture_manager::MindControlLink,
    /// Foot `+0x68F..+0x691`, cleared by the Foot constructor
    /// (`0x004D33D2..0x004D33DE`) and written only by `sim::building_entry`.
    #[serde(default)]
    pub(crate) building_entry: crate::sim::building_entry::BuildingEntryLatches,
    /// Shared signed Techno+0x2FC, with aircraft release/dock state where
    /// applicable. The `ammo` owner exposes the count's native mutations.
    ammo: Option<TechnoAmmo>,
    /// Techno+1FC/+204, constructed running at (binary frame,0) by
    /// TechnoClass6F2CE7..6F2CF3. Independent of the weapon rearm clock.
    ammo_reload_timer: crate::sim::timer::CdTimer,
    /// The spot an infantryman holds in its cell, an [`InfantrySpot`] cache
    /// that `movement::foot_mark` owns.
    ///
    /// [`InfantrySpot`]: crate::sim::movement::foot_mark::InfantrySpot
    pub(crate) sub_cell: crate::sim::movement::foot_mark::InfantrySpot,
    /// `Crushable=` and `DeployedCrushable=`, a [`CrushableFacts`] that
    /// construction stamps.
    ///
    /// [`CrushableFacts`]: crate::sim::world::CrushableFacts
    pub(crate) crushable_facts: crate::sim::world::CrushableFacts,
    /// Techno `+0x2A4`, a [`CrushImmunity`] that `sim::deploy` owns.
    ///
    /// [`CrushImmunity`]: crate::sim::deploy::CrushImmunity
    #[serde(default)]
    pub(crate) native_crush_immunity: crate::sim::deploy::CrushImmunity,
    /// The image a harvester shows while it unloads, an [`UnloadImage`] that
    /// `miner::refinery_dock` owns.
    ///
    /// [`UnloadImage`]: crate::sim::miner::UnloadImage
    pub display_type_override: crate::sim::miner::UnloadImage,
    /// Techno `+0x338`, a [`CapturedInfantryType`] that `world::world_orders`
    /// owns.
    ///
    /// [`CapturedInfantryType`]: crate::sim::world::CapturedInfantryType
    pub(crate) capture_infantry_type_index: crate::sim::world::CapturedInfantryType,
    /// A Unit's `IdleWanderDirection` (`+0x6D4`), an [`IdleWander`] that
    /// `sim::visceroid` owns.
    ///
    /// [`IdleWander`]: crate::sim::visceroid::IdleWander
    #[serde(default)]
    pub(crate) idle_wander: crate::sim::visceroid::IdleWander,
    /// Infantry+6D9, initialized clear at517A98. Building crew producers
    /// mark it before death Unlimbo443127 or after sale Unlimbo44A747;
    /// placement, ownership transfer and removal never clear it.
    #[serde(default)]
    nominal_survivor: bool,
    /// The deploy animation (`TechnoClass+0x130`) and Jumpjet landing request
    /// (`+0x134`), a [`DeployAttachment`] that `game_entity::simple_deploy`
    /// owns.
    ///
    /// [`DeployAttachment`]: simple_deploy::DeployAttachment
    deploy_attachment: simple_deploy::DeployAttachment,
    /// Unit+0x68C: runtime Deploy continuation, not the type's DeployToFire;
    /// a [`DeployContinuation`] that `mcv_deploy` owns.
    ///
    /// [`DeployContinuation`]: crate::sim::mcv_deploy::DeployContinuation
    #[serde(default)]
    pub(crate) mcv_deploy_pending: crate::sim::mcv_deploy::DeployContinuation,
    /// Foot `+0x688`, a [`RetargetAfterStop`] that `combat::greatest_threat`
    /// owns.
    ///
    /// [`RetargetAfterStop`]: crate::sim::combat::greatest_threat::RetargetAfterStop
    #[serde(default)]
    pub(crate) foot_retarget_after_stop: crate::sim::combat::greatest_threat::RetargetAfterStop,
    /// SuspendedTarCom (`TechnoClass+0x2B8`), a [`SuspendedTarget`] that
    /// `mission::authority` owns.
    ///
    /// [`SuspendedTarget`]: crate::sim::mission::authority::SuspendedTarget
    pub suspended_attack_target: crate::sim::mission::authority::SuspendedTarget,
    /// Active House/base-defence recruitment, archive and attacker-cooldown
    /// bytes. Snapshot migration defaults reproduce Techno construction.
    #[serde(default)]
    pub(crate) base_defense_response: BaseDefenseResponseState,
    /// The actual Spark system link (`TechnoClass+0x308`), shared by
    /// FireAt and Cyborg AI; particles::spawn owns its mutations.
    #[serde(default)]
    pub(crate) spark_particle_system: ParticleSystemSlot,
    /// The Fire system link (`TechnoClass+0x304`) FireAt's
    /// `UseFireParticles` arm creates (`0x006FF1A7`). It is released by
    /// [`Self::release_fire_particle_system`].
    #[serde(default)]
    pub(crate) fire_particle_system: ParticleSystemSlot,
    /// The Railgun system link (`TechnoClass+0x314`) FireAt's `IsRailgun`
    /// arm creates; it gates the next railgun shot until the system expires.
    #[serde(default)]
    pub(crate) railgun_particle_system: ParticleSystemSlot,
    /// The damage-Smoke system handle (`TechnoClass+0x310`), a
    /// [`DamageSmoke`] that `particles::spawn` owns.
    ///
    /// [`DamageSmoke`]: crate::sim::particles::spawn::DamageSmoke
    #[serde(default)]
    pub damage_smoke_system_id: Sparse<crate::sim::particles::spawn::DamageSmoke>,
    /// The passengers a transport's Unload keeps aboard (`UnitClass+0x6E4`),
    /// an [`UnloadKeep`] that `transport_unload` owns.
    ///
    /// [`UnloadKeep`]: crate::sim::transport_unload::UnloadKeep
    #[serde(default)]
    pub(crate) transport_unload_keep_count: crate::sim::transport_unload::UnloadKeep,
    /// Tiberian Sun's limpets (Firestorm TechnoClass+0x214/+0x218), a
    /// [`Limpets`] that `sim::limpet` owns. Nothing unless a `LimpetFactor=`
    /// warhead hit the object; [`FootSpeedState::limpeted`] spares the speed
    /// query this read otherwise.
    ///
    /// [`Limpets`]: crate::sim::limpet::Limpets
    /// [`FootSpeedState::limpeted`]: crate::sim::components::FootSpeedState::limpeted
    #[serde(default)]
    pub(crate) limpets: crate::sim::limpet::Limpets,
    /// Tiberian Sun's web timer (Firestorm InfantryClass+0x370), a
    /// [`WebTimer`] that `sim::infantry` owns. Nothing unless a `Webby=`
    /// warhead webbed the man; a byte in his [`InfantryRuntime`] spares
    /// every other object this read.
    ///
    /// [`WebTimer`]: crate::sim::infantry::WebTimer
    /// [`InfantryRuntime`]: crate::sim::infantry::InfantryRuntime
    #[serde(default)]
    pub(crate) web: crate::sim::infantry::WebTimer,
    /// The Ares 3.0 TechnoExt and BuildingExt state, an [`AresPart`] kept out
    /// of line and only once Ares code writes it.
    #[serde(default)]
    pub(crate) ares: Sparse<AresPart>,
}

/// The Ares 3.0 extension state of an object (its TechnoExt and BuildingExt
/// fields). A [`Sparse`] in [`Seldom::ares`] holds it, and only code that
/// runs while Ares plays ([`RuleSet::ares`]) writes it, so a stock game's
/// objects read the shared default and store nothing. Each field keeps its
/// owning module and visibility.
///
/// [`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresPart {
    /// Ares builtin attachments: ordered instance vector, owned by attach_effect.
    #[serde(default)]
    attach_effects: attach_effect::AttachEffects,
    /// Ares100460A0's derived `Techno+0x160` and `+0x158`, while the
    /// attachments make them differ from the permanent crate baselines
    /// (Ext+80 and Ext+88, [`CrateMultipliers`]); `None` reads the baseline.
    /// Owned by attach_effect.
    ///
    /// [`CrateMultipliers`]: crate::sim::crates::CrateMultipliers
    #[serde(default)]
    attached_firepower: Option<crate::util::native_x87::NativeF64Bits>,
    #[serde(default)]
    attached_armor: Option<crate::util::native_x87::NativeF64Bits>,
    /// Ares100460A0's derived Foot `+0x580`, likewise against the Ext+90
    /// baseline; set together with `FootSpeedState`'s `attached` byte.
    #[serde(default)]
    attached_speed: Option<crate::util::native_x87::NativeF64Bits>,
    /// Ares RecalculateStats1004617D/1004613B ORs descriptor+38 into the
    /// raw cloak capability, leaving the permanent crate Ext+98 alone
    /// ([`StealthAbility`](crate::sim::cloak_disguise::StealthAbility)).
    #[serde(default)]
    attached_cloak: bool,
    /// Ares BuildingExt+0x50 `SecretLab_Placed` (constructor false): the
    /// lab's UpdateSecretLab (10013700) has rolled its boon
    /// (`sim::secret_lab`).
    #[serde(default)]
    ares_secret_lab_placed: bool,
    /// Ares3.0 TechnoExt+40, initialized by1004A776..1004A791 and
    /// transferred by10045B54. Capture preserves this Country identity.
    original_factory_country: Option<crate::rules::ruleset::CountryIdx>,
    /// Ares3.0 TechnoExt+8 `idxSlot_Wave`: the weapon index (a BYTE) of the
    /// last wave this object fired. CreateWave 10055160 writes it before the
    /// WaveClass constructor; WaveClass_Update_Beam 10057290 reads it for the
    /// owner's range test and GetFLH.
    #[serde(default)]
    ares_wave_weapon_slot: u8,
    /// A building's Ares Prism network (BuildingExt `+0x10`), an
    /// [`AresPrismForwarding`] that `techno_ai::building_missions` owns.
    ///
    /// [`AresPrismForwarding`]: crate::sim::world::AresPrismForwarding
    #[serde(default)]
    pub(crate) ares_prism: crate::sim::world::AresPrismForwarding,
    /// BuildingExt `AboutToChronoshift`, from the Ares ChronoWarp's arm
    /// until its state machine returns the building (`superweapon::chronosphere`).
    #[serde(default)]
    ares_chronoshifting: bool,
    /// The DropPod locomotor an Ares DropPod launch gives a Foot
    /// (TechnoExt::CreateWithDroppod `10044030`), piggybacking the Foot's
    /// own locomotor until it lands (`superweapon::drop_pod`).
    #[serde(default)]
    ares_drop_pod: Option<crate::sim::superweapon::drop_pod::DropPodFlight>,
    /// Ares 3.0 TechnoExt `AltOccupation` (`+0x99`, set at `+0x9A`): whether
    /// a Unit's last raw mark (vt+0xF0) chose the deck plane, which its next
    /// unmark also clears. Only `Simulation::track_raw_mark_at` writes it.
    #[serde(default)]
    ares_alt_occupation: Option<bool>,
    /// Ares TechnoExt+1C PoweredUnitClass of a `PoweredBy=` type, owned by
    /// `sim::powered_by`.
    #[serde(default)]
    pub(crate) powered_by: Option<crate::sim::powered_by::PoweredBySource>,
    /// Ares TechnoExt+18 JammerClass and BuildingExt+40 RegisteredJammers,
    /// owned by `sim::radar_jammer`.
    #[serde(default)]
    pub(crate) radar_jam: crate::sim::radar_jammer::RadarJamState,
    /// Ares BuildingExt+4C SensorArrayActiveCounter, owned by
    /// `sim::sensor_lifecycle`.
    #[serde(default)]
    pub(crate) sensor_array_counter: crate::sim::sensor_lifecycle::SensorArrayCounter,
    /// Ares BuildingExt DockReloadTimers, owned by
    /// `sim::docking::airfield_reload`.
    #[serde(default)]
    pub(crate) ares_dock_reload_timers: crate::sim::docking::airfield_reload::DockReloadTimers,
    /// A firestorm wall section's FirestormWallFrame (Building+0x61C),
    /// owned by `sim::ares_firestorm`.
    #[serde(default)]
    pub(crate) ares_firestorm_wall: crate::sim::ares_firestorm::FirestormWallFrame,
    /// Ares TechnoExt+0x44 SonarTimer (constructor stopped): while it runs,
    /// CloakDisallowed (10043A40) keeps the object from cloaking.
    /// SW_SonarPulse::Activate100753A0 and the warhead `Sonar.Duration`
    /// aftermath (1004AB50, `vehicle_theft::driver_kill`) extend it.
    #[serde(default)]
    pub(crate) sonar_timer: crate::sim::timer::CdTimer,
    #[serde(default)]
    pub(crate) vehicle_driver: crate::sim::vehicle_theft::VehicleDriverState,
    /// Ares TechnoExt+A8/AC, owned by sim::bounty; presentation only.
    #[serde(default)]
    pub(crate) bounty_display: crate::sim::bounty::BountyDisplayState,
    /// Ares TechnoExt+50 DisableWeaponTimer (allocator 10042CA0: StartTime
    /// -1, TimeLeft 0). The ReceiveDamage aftermath starts it with
    /// `DisableWeapons.Duration` (`vehicle_theft::driver_kill`); GetFireError
    /// answers Rearm while it runs (`combat::fire_error_world`).
    #[serde(default)]
    ares_disable_weapons: crate::sim::timer::CdTimer,
    /// Ares TechnoExt+0x5C SelfHealingCombatTimer (StartTime -1, TimeLeft
    /// 0). The ReceiveDamage aftermath starts it with the type's
    /// `SelfHealing.CombatDelay` (`vehicle_theft::driver_kill`); while it
    /// runs, GetSelfHealAmount (10044E80, `combat::veterancy`) heals nothing.
    #[serde(default)]
    pub(crate) ares_self_heal_combat: crate::sim::timer::CdTimer,
    /// A building's DisplayProductionTo (`BuildingClass+0x210`), which only
    /// Ares writes: a [`DisplayProductionTo`] that `sim::spy_infiltration`
    /// owns.
    ///
    /// [`DisplayProductionTo`]: crate::sim::spy_infiltration::DisplayProductionTo
    #[serde(default)]
    pub(crate) display_production_to: crate::sim::spy_infiltration::DisplayProductionTo,
    /// A building's Ares `OwnerBeforeRaid` (BuildingExt `+0x8`), a
    /// [`RaidState`] that `sim::ares_garrison` owns.
    ///
    /// [`RaidState`]: crate::sim::ares_garrison::RaidState
    #[serde(default)]
    pub(crate) ares_raid: crate::sim::ares_garrison::RaidState,
    /// The Ares TechnoExt `PayloadCreated` (`+0x9E`), an
    /// [`InitialPayloadState`] that `sim::ares_transports` owns.
    ///
    /// [`InitialPayloadState`]: crate::sim::ares_transports::InitialPayloadState
    #[serde(default)]
    pub(crate) ares_initial_payload: crate::sim::ares_transports::InitialPayloadState,
    /// Ares BuildingExt CashUpgradeTimers (`+0x54`, `+0x60`, `+0x6C`): one
    /// per upgrade slot, at TimerStruct's default (no anchor, nothing left)
    /// until Ares' ProduceCash hooks start them (`sim::credit_income`).
    /// Hashed while started.
    #[serde(default)]
    pub(crate) cash_upgrade_timers: [crate::sim::timer::CdTimer; 3],
    /// The type's Ares `FactoryPlant.Multiplier` when it is not 1.0, retained
    /// beside the object's tracking facts, whose `Cost_Of` reads it
    /// (`sim::house_tracking::retained_plant_multiplier`). Hashed while set.
    #[serde(default)]
    pub(crate) factory_plant_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
}

impl AresPart {
    /// Whether this entity has neither active Ares attachments nor a pending
    /// self-attachment whose type declares one.
    #[inline]
    pub(crate) fn attach_effects_idle(
        &self,
        object: &crate::rules::object_type::ObjectType,
    ) -> bool {
        self.attach_effects.is_idle(object)
    }
}

impl crate::util::sparse::SparseDefault for AresPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AresPart> = std::sync::LazyLock::new(AresPart::default);
        &DEFAULT
    }
}

/// Old layout bombs decoded off the entity records, keyed by carrier.
pub(crate) fn take_legacy_bombs() -> std::collections::BTreeMap<u64, crate::sim::bomb::Bomb> {
    legacy_bomb_wire::take_decoded()
}

/// Clear any old-layout bomb records before a new snapshot decode.
pub fn clear_legacy_bomb_decode() {
    legacy_bomb_wire::clear_decoded();
    legacy_bomb_wire::clear_seeded();
}

/// Old layout slave managers decoded off the entity records, keyed by master.
pub(crate) fn take_legacy_slave_managers()
-> std::collections::BTreeMap<u64, crate::sim::slave_manager::SlaveManager> {
    legacy_slave_wire::take_decoded()
}

/// Clear any old-layout slave-manager records before a new snapshot decode.
pub fn clear_legacy_slave_manager_decode() {
    legacy_slave_wire::clear_decoded();
    legacy_slave_wire::clear_seeded();
}

/// Old layout miner records decoded off the entity records, keyed by owner.
pub(crate) fn take_legacy_miners() -> std::collections::BTreeMap<u64, crate::sim::miner::Miner> {
    legacy_miner_wire::take_decoded()
}

/// Clear any old-layout miner records before a new snapshot decode.
pub fn clear_legacy_miner_decode() {
    legacy_miner_wire::clear_decoded();
    legacy_miner_wire::clear_seeded();
}

mod behind_indicator;
mod construction_stage;
mod gunner;
mod simple_deploy;
mod voxel_recoil;

#[cfg(test)]
#[cfg(tests_sim_c_g)]
#[test]
fn a_stock_game_rejects_saved_delivery_base_override_and_keeps_base_space() {
    let mut entity = GameEntity::test_default_of_category(
        1,
        "YARD",
        "Americans",
        20,
        20,
        EntityCategory::Structure,
    );
    assert!(entity.validate_ares_compatibility(false).is_ok());
    assert!(entity.unit_delivery_provides_base_space());
    entity.unit_delivery_no_base = true;
    assert_eq!(
        entity.validate_ares_compatibility(false),
        Err("delivery base overrides require a game Ares plays in")
    );
}

impl GameEntity {
    /// The type's signed `Sight=` in cells, as this object carries it.
    pub fn sight_range(&self) -> i32 {
        self.seldom.sight.range()
    }

    /// Read-only Phobos shield state for presentation. Construction and the
    /// shield owner retain simulation-side mutation authority.
    pub fn shield(&self) -> Option<&crate::sim::shield::ShieldState> {
        self.seldom.shield.as_deref()
    }

    /// Phobos `TechnoExt::AutoDeathTimer`; an unstarted clock reads as
    /// `start_frame() == PAUSED_START_FRAME`, which is `HasStarted() == false`.
    pub fn auto_death_timer(&self) -> crate::sim::timer::CdTimer {
        self.seldom.auto_death_timer
    }

    pub(crate) fn auto_death_timer_mut(&mut self) -> &mut crate::sim::timer::CdTimer {
        &mut self.seldom.auto_death_timer
    }

    pub fn passenger_deletion_timer(&self) -> crate::sim::timer::CdTimer {
        self.seldom.passenger_deletion_timer
    }

    pub(crate) fn passenger_deletion_timer_mut(&mut self) -> &mut crate::sim::timer::CdTimer {
        &mut self.seldom.passenger_deletion_timer
    }

    /// Infantry+6D9: building survivor identity, not Type.Nominal.
    /// Added_To_Game502C3C skips its active counter; UI-name51F2C0 uses
    /// TXT_TECHNICIAN. The flag persists across placement and capture.
    pub fn is_nominal_survivor(&self) -> bool {
        self.seldom.nominal_survivor
    }

    /// The two building crew producers' stores443127 and44A747.
    pub(crate) fn mark_nominal_survivor(&mut self) {
        debug_assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.nominal_survivor = true;
    }

    /// Whether an Ares ChronoWarp holds this building warped out. Only Ares
    /// code writes it, so in a game Ares doesn't play in it stays false.
    pub(crate) fn ares_chronoshifting(&self) -> bool {
        self.seldom.ares.ares_chronoshifting
    }

    /// Set the Ares building-chronoshift latch (paired with `HotStatus::enter_warp_out`
    /// inside [`crate::sim::entity_store::EntityStore::begin_ares_chronoshift`]).
    pub(crate) fn begin_ares_chronoshift_flag(&mut self) {
        self.seldom.ares.ares_chronoshifting = true;
    }

    /// Clear the Ares building-chronoshift latch (paired with `HotStatus::exit_warp_out`
    /// inside [`crate::sim::entity_store::EntityStore::end_ares_chronoshift`]).
    pub(crate) fn end_ares_chronoshift_flag(&mut self) {
        self.seldom.ares.ares_chronoshifting = false;
    }

    /// The DropPod locomotor carrying this Foot, if any.
    pub fn ares_drop_pod(&self) -> Option<crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod
    }

    /// LocomotionClass::ChangeLocomotorTo(DropPod) (`10044083..100440FA`):
    /// a fresh DropPod locomotor piggybacks the Foot's own.
    pub(crate) fn begin_ares_drop_pod(&mut self, start_frame: u32) {
        self.seldom.ares.ares_drop_pod =
            Some(crate::sim::superweapon::drop_pod::DropPodFlight::starting_at(start_frame));
    }

    /// The DropPod locomotor's own fields, for its Move_To.
    pub(crate) fn ares_drop_pod_mut(
        &mut self,
    ) -> Option<&mut crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod.as_mut()
    }

    /// The landed pod's End_Piggyback (`0x004B5CEE`): the Foot's own
    /// locomotor is current again.
    pub(crate) fn end_ares_drop_pod(&mut self) {
        self.seldom.ares.ares_drop_pod = None;
    }

    /// The plane this Unit's last raw mark chose (TechnoExt `AltOccupation`),
    /// `true` for the deck, while that mark stands.
    pub(crate) fn ares_alt_occupation(&self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation
    }

    /// A raw mark (vt+0xF0) records the plane it chose.
    pub(crate) fn mark_ares_alt_occupation(&mut self, on_deck: bool) {
        self.seldom.ares.ares_alt_occupation = Some(on_deck);
    }

    /// The unmark reads the recorded plane and forgets it.
    pub(crate) fn take_ares_alt_occupation(&mut self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation.take()
    }

    /// Ares PlaceUnits' (10075A60) `Deliver.BaseNormal=no` mark. Only Ares
    /// code calls it, so in a game Ares doesn't play in every building keeps
    /// its base space.
    pub(crate) fn set_unit_delivery_base_normal(&mut self, base_normal: bool) {
        self.unit_delivery_no_base = self.category() == EntityCategory::Structure && !base_normal;
    }

    pub(crate) fn ares_super_weapon(&self) -> Option<crate::sim::hunter_seeker::AttachedSuper> {
        self.attachments().rare_links.ares_super_weapon
    }

    pub(crate) fn set_ares_super_weapon(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
    ) {
        self.attachments_mut().rare_links.ares_super_weapon = Some(origin);
    }

    pub(crate) fn ares_super_target(&self) -> Option<(u16, u16)> {
        self.attachments().rare_links.ares_super_target
    }

    /// SW_EMPulse::Activate's two stores (10071245..1007126C).
    pub(crate) fn attach_ares_super_target(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        self.attachments_mut().rare_links.ares_super_weapon = Some(origin);
        self.attachments_mut().rare_links.ares_super_target = target;
    }

    /// Saved extension effects must be admitted by the game that resumes
    /// them: a game Ares plays in (`ares`, [`RuleSet::ares`]).
    /// Keep the raw delivery override private to its entity owner.
    ///
    /// [`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
    pub(crate) fn validate_ares_compatibility(&self, ares: bool) -> Result<(), &'static str> {
        if !ares && self.unit_delivery_no_base {
            return Err("delivery base overrides require a game Ares plays in");
        }
        if !ares
            && (self.attachments().rare_links.ares_super_weapon.is_some()
                || self.attachments().rare_links.ares_super_target.is_some())
        {
            return Err("attached superweapons require a game Ares plays in");
        }
        Ok(())
    }

    pub(crate) fn unit_delivery_provides_base_space(&self) -> bool {
        !self.unit_delivery_no_base
    }

    /// Retained scoring and house-count inputs for this actor's type.
    pub(in crate::sim) fn tracking_facts(&self) -> &crate::sim::house_tracking::TrackingFacts {
        &self.seldom.tracking_facts
    }

    /// The lifecycle and scoring paths read these inputs without a RuleSet.
    /// Construction and live type stores bind them as part of the type projection.
    pub(in crate::sim) fn stamp_scoring_flags(
        &mut self,
        _: crate::sim::world::TypeProjectionWrite,
        object: Option<&crate::rules::object_type::ObjectType>,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.seldom.tracking_facts =
            crate::sim::house_tracking::TrackingFacts::of(self.category(), object, rules);
        if let Some(multiplier) =
            crate::sim::house_tracking::retained_plant_multiplier(self.category(), object, rules)
        {
            self.seldom.ares.factory_plant_multiplier = Some(multiplier);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim) fn tracking_facts_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::house_tracking::TrackingFacts {
        &mut self.seldom.tracking_facts
    }

    /// The infantry house-total latches (`Techno+0x438/+0x439`). Only
    /// `sim::house_tracking` can change them; the mutable borrow exists so
    /// that owner can reach the latches stored on the object.
    pub(crate) fn house_tracking_latches(
        &self,
    ) -> crate::sim::house_tracking::InfantryTrackingLatches {
        self.seldom.house_tracking_latches
    }

    pub(super) fn house_tracking_latches_mut(
        &mut self,
        _: crate::sim::house_tracking::TrackingWrite,
    ) -> &mut crate::sim::house_tracking::InfantryTrackingLatches {
        &mut self.seldom.house_tracking_latches
    }

    /// The shared signed Techno ammo, including negative/unlimited counts.
    pub fn ammo(&self) -> Option<&TechnoAmmo> {
        self.seldom.ammo.as_ref()
    }

    /// Current signed ammo count (`-1` for unlimited), skipping `Box<Seldom>`
    /// whenever the entity holds the default unlimited count.
    #[inline]
    pub fn ammo_current(&self) -> i32 {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_AMMO) == 0 {
            debug_assert_eq!(self.seldom.ammo.as_ref().map_or(-1, |a| a.current()), -1);
            return -1;
        }
        self.seldom.ammo.as_ref().map_or(-1, |a| a.current())
    }

    /// Mutations remain on the shared ammo owner, rather than a caller's copy.
    pub fn ammo_mut(&mut self) -> Option<&mut TechnoAmmo> {
        if self.seldom.ammo.is_some() {
            self.seldom_fire_flags |= SELDOM_FIRE_AMMO;
        }
        self.seldom.ammo.as_mut()
    }

    /// Building442C81, Unit735592, Infantry517D69 and Aircraft414033 writes.
    pub(crate) fn initialize_ammo_from_type(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
    ) {
        let ammo = TechnoAmmo::from_type(object);
        self.set_seldom_fire_flag(SELDOM_FIRE_AMMO, ammo.current() != -1);
        self.seldom.ammo = Some(ammo);
    }

    /// The authoritative Techno reload clock, preserved verbatim in saves.
    pub fn ammo_reload_timer(&self) -> crate::sim::timer::CdTimer {
        self.seldom.ammo_reload_timer
    }

    /// Ares BuildingClass_FireLaser (10016490) starts this clock (YRpp's
    /// `ReloadTimer`, Techno+1FC) with a Prism support beam's downtime.
    pub(crate) fn start_prism_support_downtime(&mut self, now: i32, duration: i32) {
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    /// Techno ReceiveDamage701ADB..701B62, after the early immunity gates
    /// and before the bunker/warhead gates. StartReloading is unconditional
    /// after the count write; its own full-count check decides the timer.
    pub(crate) fn reduce_ammo_for_damage(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        damage: i32,
        now: i32,
    ) {
        if !object.damage_reduces_readiness {
            return;
        }
        if let Some(ammo) = self.ammo_mut() {
            ammo.reduce_readiness(
                damage,
                object.strength,
                object.ammo,
                object.readiness_reduction_multiplier,
            );
            self.start_reloading_ammo(object, now);
        }
    }

    /// TechnoClass::StartReloading6FB080: current type/count, signed raw
    /// frames and wrapping integer products; a full count leaves the clock.
    pub(crate) fn start_reloading_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) {
        let Some(ammo) = self.ammo() else {
            return;
        };
        let current = ammo.current();
        if current >= object.ammo {
            return;
        }
        let duration = if current == 0 && object.empty_reload != -1 {
            object.empty_reload
        } else {
            let quotient = if object.pip_wrap() == 0 {
                1
            } else {
                // IDIV's signed quotient, truncated toward zero. Native
                // faults on the one overflowing pair (Ammo=-2147483648 with
                // PipWrap=-1); outside data never stops the game, so that
                // pair wraps to i32::MIN instead.
                current.wrapping_div(object.pip_wrap())
            };
            object.reload.wrapping_add(
                object
                    .reload_increment
                    .wrapping_mul(quotient)
                    .wrapping_mul(quotient),
            )
        };
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    /// UnitClass::Reload736CA0, reached at UnitAI736689 only. MobileFire=no
    /// uses ILocomotion+10; a moving positive clock is re-anchored, not paused.
    /// The inherited Techno Reload6FB010 then adds at most one round, or
    /// Ares' amount when Ares plays (`ares`, see [`Self::reload_techno_ammo`]).
    pub(crate) fn reload_unit_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) -> Result<(), String> {
        if !object.mobile_fire {
            let moving = crate::sim::movement::motion_query::is_moving(self).ok_or_else(|| {
                "Unit Reload736CA0 requires ILocomotion+10 (E_POINTER)".to_owned()
            })?;
            let remaining = self.seldom.ammo_reload_timer.remaining(now);
            if moving && remaining > 0 {
                self.seldom
                    .ammo_reload_timer
                    .start(now, remaining.wrapping_add(1));
            }
        }
        self.reload_techno_ammo(object, now, ares);
        Ok(())
    }

    /// Whether [`Self::reload_unit_ammo`] can change anything at `now`, or
    /// answers its missing-locomotor error: a moving Unit without
    /// `MobileFire=` re-anchors a running clock, and a round can reload.
    pub(crate) fn reload_unit_ammo_writes(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        (!object.mobile_fire
            && crate::sim::movement::motion_query::is_moving(self)
                .is_none_or(|moving| moving && self.seldom.ammo_reload_timer.remaining(now) > 0))
            || self.techno_ammo_reloads(object, now)
    }

    /// Whether [`Self::reload_techno_ammo`] reloads a round at `now`.
    pub(crate) fn techno_ammo_reloads(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        object.ammo != -1
            && self.ammo().is_some_and(|ammo| ammo.current() < object.ammo)
            && self.seldom.ammo_reload_timer.remaining(now) == 0
    }

    /// gamemd.exe TechnoClass::Reload0x006FB010, shared by Unit's override
    /// and Ares InfantryClass_Update_Reload10047980 (gamemd51BCB2). When
    /// Ares plays (`ares`, [`RuleSet::ares`]), its ReloadAmount (10047A70,
    /// hook 0x6FB05B) sets the rounds in place of one.
    ///
    /// [`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
    pub(crate) fn reload_techno_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) {
        if self.techno_ammo_reloads(object, now) {
            let ammo = self.ammo_mut().unwrap();
            if ares {
                ammo.reload_rounds(
                    object.techno_combat().ammo().reload_amount(ammo.current()),
                    object.ammo,
                );
            } else {
                ammo.reload_round();
            }
            // Foot/Unit Mark(2)4D3780 returns immediately, before any
            // callback or spatial write. No redraw event is synthesized.
            self.start_reloading_ammo(object, now);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ammo_for_test(&mut self, ammo: Option<TechnoAmmo>) {
        let _ = self.note_names();
        self.set_seldom_fire_flag(
            SELDOM_FIRE_AMMO,
            ammo.as_ref().is_some_and(|a| a.current() != -1),
        );
        self.seldom.ammo = ammo;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_warp_delay_for_test(&self) -> i32 {
        self.chrono_warp_delay()
    }

    /// Techno+0x284, the Chronosphere warp-in's frames.
    pub(crate) fn chrono_warp_delay(&self) -> i32 {
        self.seldom.chrono_warp_delay.get()
    }

    /// A fixture's delay.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_chrono_warp_delay(&mut self, frames: i32) {
        self.seldom.chrono_warp_delay.store(frames);
    }
}

impl GameEntity {
    /// Native703860 base decision through the shared cloak owner. Accepted
    /// Technos have one real owner; retained +41A belongs to discovery, not cloak.
    /// `owned_by_current_house` is that +41A as the caller reads it: drawing
    /// the actual byte, shared decisions
    /// [`Simulation::shared_owned_by_current_house`](crate::sim::world::Simulation::shared_owned_by_current_house).
    /// A Building with a nonzero fade stage (`+0x6ED`) answers through its
    /// own override (`BuildingClass::GetVisualState @ 0x004544A0`).
    pub fn visual_character(
        &self,
        cloaking_stages: i32,
        invisible: bool,
        owned_by_current_house: bool,
        query: crate::sim::cloak_disguise::VisualCharacterQuery,
    ) -> u8 {
        // FootClass::VisualCharacter (`0x004DA4E0`) takes a nonzero answer of
        // the locomotor's first: Tunnel's (`0x007291D0`) is Ripple (4), or
        // Hidden (5) for a forced query, while it travels underground.
        if self
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::underground)
        {
            return 4 + u8::from(query.forced());
        }
        let stage = self.building_cloak_stage();
        if stage != 0 {
            return crate::sim::cloak_disguise::building_stage_visual_character(
                stage,
                owned_by_current_house,
                true,
                query,
            );
        }
        let (state, progress) = self.cloak()
            .map_or((0, 0), |c| (c.state(), c.depth() as i32));
        crate::sim::cloak_disguise::visual_character(
            state,
            progress,
            cloaking_stages,
            invisible,
            self.category == EntityCategory::Structure,
            owned_by_current_house,
            true,
            query,
        )
    }

    /// A Building's fade stage, `BuildingClass+0x6ED` (0 opaque, 15 faded
    /// out); 0 for every other object.
    pub fn building_cloak_stage(&self) -> u8 {
        self.cloak()
            .map_or(0, crate::sim::cloak_disguise::CloakRuntime::building_stage)
    }

    /// The building door's phase.
    pub fn door_phase(&self) -> crate::sim::door::DoorPhase {
        self.seldom.door.phase()
    }

    pub(crate) fn door_draw_progress(&self, frame: u32) -> f64 {
        self.seldom.door.draw_progress(frame)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn door_timer_fields(&self) -> (i32, i32, i32) {
        self.seldom.door.timer_fields()
    }

    pub fn open_door(&mut self, ticks: u32, frame: u32) {
        self.seldom.door.open(ticks, frame);
    }

    pub(crate) fn close_door(&mut self, ticks: u32, frame: u32) {
        self.seldom.door.close(ticks, frame);
    }

    pub(crate) fn reverse_door(&mut self, frame: u32) {
        self.seldom.door.reverse(frame);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_door_for_test(&mut self, frame: u32) {
        self.advance_door(frame)
    }

    pub(crate) fn advance_door(&mut self, frame: u32) {
        self.seldom.door.advance(frame);
    }

    /// Whether the door stands open or closed: [`Self::door_advances`] is
    /// false at every frame.
    pub(crate) fn door_rests(&self) -> bool {
        self.seldom.door.rests()
    }

    /// Whether [`Self::advance_door`] changes the door at `frame`.
    pub(crate) fn door_advances(&self, frame: u32) -> bool {
        self.seldom.door.advances(frame)
    }

    pub(crate) fn hash_door_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.seldom.door.hash(hasher);
    }

    /// Gate open check: mission owns Open, door owns stable-open phase.
    pub(crate) fn is_open_gate(&self, mission: MissionCom) -> bool {
        mission.is_open() && self.door_phase() == crate::sim::door::DoorPhase::OpenStable
    }

    /// The building this actor is waiting to enter.
    pub fn pending_entry(&self) -> Option<u64> {
        self.attachments.as_ref()?.pending_entry.get()
    }

    pub(crate) fn install_pending_entry(&mut self, building: u64, note: NameNote) {
        self.attachments_mut().pending_entry.install(building, note);
    }

    pub(crate) fn clear_pending_entry(&mut self) {
        if let Some(fields) = self.attachments.as_mut() {
            fields.pending_entry.clear();
        }
    }

    pub(crate) fn expire_pending_entry(&mut self, expired: u64) {
        if let Some(fields) = self.attachments.as_mut() {
            fields.pending_entry.expire(expired);
        }
    }

    /// A fixture's pending entry.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_pending_entry(&mut self, target: Option<u64>) {
        match target {
            Some(building) => {
                let note = self.note_names();
                self.install_pending_entry(building, note);
            }
            None => self.clear_pending_entry(),
        }
    }

    /// The frame this entity was constructed at, used by [`EntityStore::insert`]
    /// when seeding default SoA hot columns for fixture-constructed entities.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim) fn construction_frame_hint(&self) -> u32 {
        self.seldom.radar_combat_flash.start_frame().max(0) as u32
    }

    /// Read native Doing and shared +F8 for SHP drawing, including actions
    /// absent from the generic sequence vocabulary. Presentation never advances
    /// this clock or owns a writable copy of its progress. Doing-1 is retained;
    /// the frame-selector caller owns its native default-action selection.
    /// Serves the Infantry draw-frame selector `0x00518D80`: Doing `+0x6C4`, and
    /// the Stage value `+0xF8` it takes modulo the count (`0x00518E08..0x00518E21`).
    pub fn infantry_sprite_pose(&self, stage: crate::sim::stage::StageClass) -> Option<(i32, i32)> {
        if !crate::sim::movement::infantry_action::doing_owns_sequence(self) {
            return None;
        }
        Some((self.mission_leaf.as_infantry()?.doing(), stage.value()))
    }

    /// Ask the processor to start loading what a planned move most often
    /// writes (`EntityStore::warm_movement_at`): the locomotor, the speed, the
    /// position and facing, and the path runtime. Sim-scale, results
    /// unchanged.
    #[inline]
    pub(crate) fn warm_movement_writes(&self) {
        use crate::util::prefetch::prefetch;
        if let Some(locomotor) = &self.locomotor {
            prefetch(locomotor);
        }
        prefetch(&self.foot_speed);
        prefetch(&self.position);
        prefetch(self.navigation.path_runtime());
    }

    pub fn building_upgrades(&self) -> &crate::sim::building_upgrades::BuildingUpgrades {
        &self.building.building_upgrades
    }

    pub(crate) fn advance_building_upgrade_level(
        &mut self,
        capacity: i32,
        wall_tower: bool,
    ) -> bool {
        self.building
            .building_upgrades
            .power_up(capacity, wall_tower)
    }

    pub(crate) fn commit_building_upgrade_type(&mut self, type_id: InternedId) {
        self.building.building_upgrades.commit_type(type_id);
    }

    pub(crate) fn remove_building_upgrade_level(&mut self, removed_turret: bool) -> Option<usize> {
        self.building.building_upgrades.power_down(removed_turret)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_upgrades_for_test(
        &mut self,
        count: i8,
        types: [Option<InternedId>; 3],
    ) {
        self.building.building_upgrades =
            crate::sim::building_upgrades::BuildingUpgrades::fixture(count, types);
    }

    /// Invalidate the one live Foot path head. Native callers write
    /// Foot+5E0=-1; retained suffix/reference words and the destination
    /// remain intact.
    pub(crate) fn clear_live_path_head(&mut self) {
        self.navigation.path_replay_mut().clear_live_head();
    }

    /// The spot an infantryman holds in its cell; see the field.
    /// VERA-only: the `InfantrySpot` placement cache; natively the coordinate's
    /// in-cell offset carries the spot (`0x00481180`).
    pub(crate) fn sub_cell(&self) -> Option<u8> {
        self.seldom.sub_cell.get()
    }

    /// A fixture's spot: held, or released for `None`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_cell_for_test(&mut self, sub_cell: Option<u8>) {
        match sub_cell {
            Some(spot) => self.seldom.sub_cell.hold(spot),
            None => self.seldom.sub_cell.release(),
        }
    }

    /// `TechnoClass::ArchiveTarget` (`Techno+0x218`): the base-defence
    /// responder's post, a harvester's archived ore cell and a factory's
    /// rally point share this one field, stored in
    /// [`BaseDefenseResponseState`].
    pub fn archive_target(&self) -> Option<crate::sim::combat::TargetKind> {
        self.seldom.base_defense_response.archive_target()
    }

    /// `TechnoClass::Set_ArchiveTarget @ 0x0070C610`, a plain store.
    pub fn set_archive_target(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        let _ = self.note_names();
        self.seldom.base_defense_response.set_archive_target(target);
    }

    /// Techno `+0x4F8`; see [`DeployVoiceSuppression`].
    ///
    /// [`DeployVoiceSuppression`]: crate::sim::world::DeployVoiceSuppression
    pub fn deploy_voice_suppressed(&self) -> bool {
        self.seldom.suppress_deploy_voice.get()
    }

    /// A factory's rally point is its ArchiveTarget: `BuildingClass::
    /// SetRallyPoint @ 0x00443860` archives the clicked cell through event
    /// 0x1E (`Set_ArchiveTarget`), and `BuildingClass::ExitObject_Main @
    /// 0x00443C60` reads `+0x218` for the object leaving it. The shared
    /// Building destination setter (`0x00455D50`) can also replace this
    /// archive; Stop reaches its null arm and removes the rally.
    pub fn rally_cell(&self) -> Option<(u16, u16)> {
        match self.archive_target() {
            Some(crate::sim::combat::TargetKind::Cell(rx, ry)) => Some((rx, ry)),
            _ => None,
        }
    }

    /// Techno `+0x3D4`; see [`MissionOnly`].
    ///
    /// [`MissionOnly`]: crate::sim::aircraft::MissionOnly
    pub fn is_mission_only(&self) -> bool {
        self.seldom.mission_only.get()
    }

    /// Foot `+0x424` IsOnCarryall: a Carryall carries this object
    /// (`sim::aircraft::carryall`).
    pub fn is_on_carryall(&self) -> bool {
        self.seldom.on_carryall.get()
    }

    /// AircraftUnlimbo4143A8..4143F2, only after Foot placement succeeds.
    /// GetWeapon(0) uses the same tier/slot authority as production combat.
    /// Phobos `IsALoaner` supplies the whole +3D4 answer when authored.
    pub(crate) fn retain_aircraft_unlimbo_control(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        type_id: &str,
    ) {
        if self.category != EntityCategory::Aircraft {
            return;
        }
        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, type_id)
        else {
            return;
        };
        // Phobos AircraftClass_UnLimbo_CargoPlane @ 0x4143A8: an authored
        // IsALoaner writes +0x3D4 and skips the stock branches below;
        // SkipGameCode 0x4143F2 resumes at the UnLimbo tail.
        if rules.phobos()
            && let Some(is_a_loaner) = object.phobos_is_a_loaner()
        {
            self.seldom.mission_only.apply_is_a_loaner(is_a_loaner);
            return;
        }
        let camera =
            crate::sim::combat::combat_weapon::primary_for_tier(object, self.veterancy.rank())
                .and_then(|id| rules.weapon(id))
                .is_some_and(|weapon| weapon.camera);
        if !object.selectable || !object.landable || camera {
            self.seldom.mission_only.mark();
        }
    }

    /// The rest of AircraftClass::Unlimbo's tail, after the retained +3D4
    /// ([`Self::retain_aircraft_unlimbo_control`]): the Stage restarts at 0
    /// with rate 1 (`0x0041441C..0x00414444`), then SetSpeedFraction
    /// (vt+0x544, Foot `0x004D3710`) takes 1.0 when GetHeight (vt+0x1C8) is
    /// the type's FlightLevel (vt+0xBC), else 0 (`0x0041444E..0x0041448A`).
    /// Native comparison: tools/spatial_oracle/aircraft_unlimbo_height.json.
    pub(crate) fn finish_aircraft_unlimbo(
        &mut self,
        stage: &mut crate::sim::stage::StageClass,
        height: i32,
        flight_level: i32,
        now: i32,
    ) {
        stage.restart(0, now, 1);
        let fraction = if height == flight_level {
            crate::util::fixed_math::SIM_ONE
        } else {
            crate::util::fixed_math::SIM_ZERO
        };
        self.foot_speed.set_speed_fraction(fraction);
    }

    /// Immutable storage key. Construction and snapshot decoding establish it.
    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    /// Indexed ownership. Live transfers go through Simulation's owner lifecycle
    /// and EntityStore's index update; ordinary payload mutation cannot assign it.
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    /// Phobos `TechnoExt::WHAnimRemainingCreationInterval`: gate one
    /// detonation against this Techno's shared animation interval.
    pub(crate) fn warhead_anim_interval_allows(&mut self, interval: i32) -> bool {
        self.seldom
            .wh_anim_remaining_creation_interval
            .interval_allows(interval)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warhead_anim_interval_allows_for_test(&mut self, interval: i32) -> bool {
        self.warhead_anim_interval_allows(interval)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warhead_anim_interval_remaining_for_test(&self) -> i32 {
        self.seldom.wh_anim_remaining_creation_interval.remaining()
    }

    /// Constructor House identity, preserved across ownership transfers and load.
    pub fn initial_owner(&self) -> InternedId {
        self.seldom.initial_owner
    }

    pub(crate) fn original_factory_country(&self) -> Option<crate::rules::ruleset::CountryIdx> {
        self.seldom.ares.original_factory_country
    }

    pub(crate) fn ares_wave_weapon_slot(&self) -> u8 {
        self.seldom.ares.ares_wave_weapon_slot
    }

    /// CreateWave 10055160's write, by the wave's own creator only.
    pub(crate) fn record_ares_wave_weapon_slot(&mut self, slot: u8) {
        self.seldom.ares.ares_wave_weapon_slot = slot;
    }

    /// InitManagers1004A776 and the conversion10045B54 use the same retained
    /// identity; ordinary ownership changes never call this writer.
    pub(crate) fn initialize_factory_country(
        &mut self,
        country: Option<crate::rules::ruleset::CountryIdx>,
    ) {
        self.seldom.ares.original_factory_country = country;
    }

    pub(crate) fn building_loss_index(&self) -> i32 {
        self.building.building_loss_index
    }

    /// Building InitManagers' retained Country index (442C5C).
    pub(crate) fn initialize_building_loss_index(&mut self, country_index: i32) {
        self.building.building_loss_index = country_index;
    }

    /// Building ReceiveDamage's nonnull source House index (44298B).
    pub(crate) fn record_building_damage_house_index(&mut self, house_index: i32) {
        self.building.building_loss_index = house_index;
    }

    /// The sale's accounting gate precedes its live destruction callbacks.
    pub(crate) fn suppress_building_sale_loss(&mut self) {
        self.building.building_loss_index = -1;
    }

    /// Indexed type identity, established by construction/decoding and changed
    /// only by the same-object type-conversion owner.
    pub fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub(crate) fn secret_lab_fallback(
        &self,
    ) -> Option<(crate::rules::object_type::ObjectCategory, InternedId)> {
        self.building.secret_lab_fallback
    }

    pub(in crate::sim) fn assign_secret_lab_fallback(
        &mut self,
        production: (crate::rules::object_type::ObjectCategory, InternedId),
    ) {
        self.building.secret_lab_fallback = Some(production);
    }

    pub(crate) fn ares_secret_lab_placed(&self) -> bool {
        self.seldom.ares.ares_secret_lab_placed
    }

    /// UpdateSecretLab's roll (10013700) sets BuildingExt+0x50.
    pub(in crate::sim) fn mark_ares_secret_lab_placed(&mut self) {
        self.seldom.ares.ares_secret_lab_placed = true;
    }

    /// One rules-to-model binding for construction and live type changes.
    pub fn object_uses_voxel(
        type_id: &str,
        object: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        rules
            .art()
            .resolve_metadata_entry(type_id, &object.image)
            .map(|entry| entry.voxel)
            .unwrap_or(matches!(
                object.category,
                crate::rules::object_type::ObjectCategory::Vehicle
                    | crate::rules::object_type::ObjectCategory::Aircraft
            ))
    }

    /// This object's carrier, cargo hold and the building's separate garrison.
    pub fn passenger_role(&self) -> &PassengerRole {
        &self.attachments().passenger_role
    }

    /// Install a complete constructor or saved role supplied by a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passenger_role_for_test(&mut self, role: PassengerRole) {
        let _ = self.note_names();
        *self.attachments_mut().passenger_role = role;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn passenger_role_mut_for_test(&mut self) -> &mut PassengerRole {
        let _ = self.note_names();
        &mut self.attachments_mut().passenger_role
    }

    /// The role's own operations (`sim::passenger`) keep its invariants; the
    /// paired garrison and cargo admissions live on that owner. The role
    /// names its carrier, riders and occupants, so the entity is noted for
    /// the pointer-expiry index ([`Self::note_names`]).
    pub(crate) fn passenger_role_mut(&mut self) -> &mut PassengerRole {
        let _ = self.note_names();
        &mut self.attachments_mut().passenger_role
    }

    /// Fixtures install an old-layout bomb into the compatibility map the
    /// historical writer emits; the live world never calls this.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seed_legacy_bomb_for_test(&self, bomb: crate::sim::bomb::Bomb) {
        legacy_bomb_wire::seed(self.stable_id, bomb);
    }

    /// Fixtures install an old-layout slave manager into the same compatibility
    /// map; the historical writer and the converter read it back.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seed_legacy_slave_for_test(
        &self,
        manager: crate::sim::slave_manager::SlaveManager,
    ) {
        legacy_slave_wire::seed(self.stable_id, manager);
    }

    /// Fixtures install an old-layout miner into the compatibility map the
    /// historical writer emits; the live world never calls this.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seed_legacy_miner_for_test(&self, miner: crate::sim::miner::Miner) {
        legacy_miner_wire::seed(self.stable_id, miner);
    }

    /// The reversible mind-control manager owned by this controller, if any.
    pub fn capture_manager(&self) -> Option<&crate::sim::capture_manager::CaptureManagerState> {
        self.attachments.as_ref()?.capture_manager.as_deref()
    }

    pub(crate) fn capture_manager_mut(
        &mut self,
    ) -> Option<&mut crate::sim::capture_manager::CaptureManagerState> {
        let _ = self.note_names();
        self.attachments.as_mut()?.capture_manager.as_deref_mut()
    }

    pub(crate) fn install_capture_manager(
        &mut self,
        manager: Box<crate::sim::capture_manager::CaptureManagerState>,
    ) {
        let _ = self.note_names();
        self.attachments_mut().capture_manager = Some(manager);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_capture_manager_for_test(
        &mut self,
        manager: Box<crate::sim::capture_manager::CaptureManagerState>,
    ) {
        self.install_capture_manager(manager);
    }

    pub(crate) fn clear_capture_manager(&mut self) {
        let _ = self.note_names();
        if let Some(fields) = self.attachments.as_mut() {
            fields.capture_manager = None;
        }
    }

    /// The spawn manager owned by this parent, if any.
    pub fn spawn_manager(&self) -> Option<&crate::sim::spawn_manager::SpawnManagerState> {
        self.attachments.as_ref()?.spawn_manager.as_deref()
    }

    pub(crate) fn spawn_manager_mut(
        &mut self,
    ) -> Option<&mut crate::sim::spawn_manager::SpawnManagerState> {
        let _ = self.note_names();
        self.attachments.as_mut()?.spawn_manager.as_deref_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_manager_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::spawn_manager::SpawnManagerState> {
        self.spawn_manager_mut()
    }

    pub(crate) fn install_spawn_manager(
        &mut self,
        manager: Box<crate::sim::spawn_manager::SpawnManagerState>,
    ) {
        let _ = self.note_names();
        self.attachments_mut().spawn_manager = Some(manager);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spawn_manager_for_test(
        &mut self,
        manager: Box<crate::sim::spawn_manager::SpawnManagerState>,
    ) {
        self.install_spawn_manager(manager);
    }

    pub(crate) fn clear_spawn_manager(&mut self) {
        let _ = self.note_names();
        if let Some(fields) = self.attachments.as_mut() {
            fields.spawn_manager = None;
        }
    }

    /// The cloak runtime owned by this entity, if any.
    pub fn cloak(&self) -> Option<&CloakRuntime> {
        self.attachments.as_ref()?.cloak.as_deref()
    }

    /// The cache the owning `CloakStore` mirrors into; cloak state names no
    /// object, so this does not touch the pointer-expiry note.
    pub(crate) fn cloak_mut(&mut self) -> Option<&mut CloakRuntime> {
        self.attachments.as_mut()?.cloak.as_deref_mut()
    }

    pub fn install_cloak(&mut self, cloak: Option<Box<CloakRuntime>>) {
        let _ = self.note_names();
        if cloak.is_some() || self.attachments.is_some() {
            self.attachments_mut().cloak = cloak;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_cloak_for_test(&mut self) -> Option<Box<CloakRuntime>> {
        let _ = self.note_names();
        self.attachments.as_mut()?.cloak.take()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cloak_for_test(&mut self, cloak: Option<Box<CloakRuntime>>) {
        self.install_cloak(cloak);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cloak_mut_for_test(&mut self) -> Option<&mut CloakRuntime> {
        let _ = self.note_names();
        self.attachments.as_mut()?.cloak.as_deref_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cloak_or_insert_for_test(&mut self, current_frame: i32) -> &mut CloakRuntime {
        let _ = self.note_names();
        self.attachments_mut().cloak
            .get_or_insert_with(|| Box::new(CloakRuntime::new(current_frame)))
    }

    /// A VXL/HVA model (true) or an SHP sprite.
    pub const fn is_voxel(&self) -> bool {
        self.is_voxel
    }

    /// Install a fixture's model kind.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_voxel_for_test(&mut self, is_voxel: bool) {
        self.is_voxel = is_voxel;
    }

    /// The concrete class, fixed at construction.
    pub const fn category(&self) -> EntityCategory {
        self.category
    }

    /// AbstractClass+10, the native UniqueID.
    pub fn native_unique_id(&self) -> i32 {
        self.seldom.native_unique_id
    }

    /// The TechnoClass constructor's retained Scenario word (`+0x3C8`).
    pub fn techno_ctor_random_word(&self) -> u16 {
        self.seldom.techno_ctor_random_word
    }

    /// The native signed Techno+214 value, shared by Recruit6EAA90 and
    /// TeamAssign731060. It is independent of live Team membership.
    pub fn object_group(&self) -> i32 {
        self.seldom.object_group
    }

    /// The group the local player's keys see: +214, or the network game slot
    /// a key wrote since the last +214 write.
    pub fn control_group(&self) -> i32 {
        match self.seldom.local_control_group {
            Some(group) => group,
            None => self.seldom.object_group,
        }
    }

    /// Callers own admission/order; scenario readers and
    /// TeamType::Get_Group6F1870 supply raw signed values. Replaces a network
    /// game's local slot, as the native store overwrites the key's value.
    pub(crate) fn assign_object_group(&mut self, group: i32) {
        self.seldom.object_group = group;
        self.seldom.local_control_group = None;
    }

    /// A network game's TeamAssign731060 store (`local_control_group`).
    pub(crate) fn assign_local_control_group(&mut self, group: i32) {
        self.seldom.local_control_group = Some(group);
    }

    /// Techno+214 as Deploy7397CC and Mission_Selling44A052 copy it to the
    /// new object, carrying a network game's local slot along.
    pub(crate) fn object_group_copy(&self) -> ObjectGroupCopy {
        ObjectGroupCopy {
            object_group: self.seldom.object_group,
            local_control_group: self.seldom.local_control_group,
        }
    }

    pub(crate) fn assign_object_group_copy(&mut self, copy: ObjectGroupCopy) {
        self.seldom.object_group = copy.object_group;
        self.seldom.local_control_group = copy.local_control_group;
    }

    /// UnitClass+6C8, the next Unit in the authored FOLLOWS chain.
    pub(crate) fn unit_follower(&self) -> Option<u64> {
        self.seldom.unit_follower
    }

    /// UnitClass+6D0; this is saved state, not a derived incoming-link count.
    pub(crate) fn is_unit_follower(&self) -> bool {
        self.seldom.is_unit_follower
    }

    /// The map/owner/expiry callers own admission and ordering. In particular,
    /// changing this reference does not change either Unit's follower byte.
    pub(crate) fn set_unit_follower(&mut self, follower: Option<u64>) {
        assert_eq!(self.category, EntityCategory::Unit);
        let _ = self.note_names();
        self.seldom.unit_follower = follower;
    }

    pub(crate) fn set_is_unit_follower(&mut self, is_follower: bool) {
        assert_eq!(self.category, EntityCategory::Unit);
        self.seldom.is_unit_follower = is_follower;
    }

    pub(crate) fn production_start_price(&self) -> i32 {
        self.seldom.production_start_price
    }

    /// Factory StartProduction4C9DED writes this once on a newly created
    /// product. Hold/resume, placement and owner changes retain it (gamemd).
    pub(crate) fn record_production_start_price(&mut self, price: i32) {
        self.seldom.production_start_price = price;
    }
}

/// Fixture setup for the identity a constructor or decoder establishes.
#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    pub fn set_object_group_for_test(&mut self, group: i32) {
        self.assign_object_group(group);
    }

    pub fn set_stable_id_for_test(&mut self, stable_id: u64) {
        self.stable_id = stable_id;
    }

    /// Supply the building crew producer's retained marker in a UI fixture.
    pub fn mark_nominal_survivor_for_test(&mut self) {
        self.mark_nominal_survivor();
    }

    pub fn set_native_unique_id_for_test(&mut self, native_unique_id: i32) {
        self.seldom.native_unique_id = native_unique_id;
    }

    pub(crate) fn set_techno_ctor_random_word_for_test(&mut self, word: u16) {
        self.seldom.techno_ctor_random_word = word;
    }

    /// Before insertion only: supply the constructor and current House
    /// together. A stored entity changes only its current owner through
    /// [`EntityStore::change_owner`](crate::sim::entity_store::EntityStore::change_owner),
    /// which keeps the store's owner column.
    pub fn set_owner_for_test(&mut self, owner: InternedId) {
        self.owner = owner;
        self.seldom.initial_owner = owner;
    }

    pub fn set_type_ref_for_test(&mut self, type_ref: InternedId) {
        self.type_ref = type_ref;
    }

    /// Changes only the class tag. A fixture that needs another class's
    /// private state (a Building's body, an Infantry's runtime) constructs it
    /// with [`Self::test_default_of_category`] instead.
    pub fn set_category_for_test(&mut self, category: EntityCategory) {
        self.category = category;
    }
}

impl GameEntity {
    /// Foot `+0x688`; see [`RetargetAfterStop`].
    ///
    /// [`RetargetAfterStop`]: crate::sim::combat::greatest_threat::RetargetAfterStop
    pub fn foot_retarget_after_stop(&self) -> bool {
        self.seldom.foot_retarget_after_stop.get()
    }

    /// The barrel elevation (`+0x370`); its readers sample `current(frame)`
    /// (`FacingClass::Current @ 0x004C93D0`).
    pub fn barrel_elevation(&self) -> &crate::sim::movement::FacingClass {
        &self.seldom.barrel_elevation
    }

    /// `FacingClass::Set_Desired @ 0x004C9220` on the barrel (`+0x370`), as
    /// an EMP cannon's Missile mission aims it.
    pub(crate) fn set_barrel_elevation(&mut self, desired: u16, frame: u32) {
        self.seldom.barrel_elevation.set(desired, frame);
    }

    /// Install a fixture's barrel elevation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_barrel_elevation_for_test(&mut self, facing: crate::sim::movement::FacingClass) {
        self.seldom.barrel_elevation = facing;
    }

    /// Whether the barrel elevation still holds its constructor value, which
    /// an object that never unlimboed keeps.
    pub(crate) fn barrel_elevation_is_constructed(&self) -> bool {
        self.seldom.barrel_elevation
            == crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT)
    }

    /// `TechnoClass::Unlimbo`'s barrel writes, right after its body snap
    /// (`0x006F6DAA`): the elevation snaps level (`Set_Current(0x4000)` at
    /// `0x006F6DC3`), then turns toward the type's `FireAngle=` (`Set` at
    /// `0x006F6DF5`, [`unlimbo_barrel_target`]).
    pub(crate) fn unlimbo_barrel_elevation(&mut self, fire_angle: i32, frame: u32) {
        self.seldom.barrel_elevation.snap(BARREL_LEVEL, frame);
        self.seldom
            .barrel_elevation
            .set(unlimbo_barrel_target(fire_angle), frame);
    }

    /// Spawn owns Aircraft initialization. Legacy/headless movers may lack the
    /// Secondary controller; initialize it once from the body's heading without
    /// replacing an existing live turn. The body's rate stands in for `ROT=`:
    /// the Aircraft constructor gives both controllers that one value.
    pub fn ensure_fly_secondary_facing(&mut self, body_facing: crate::sim::movement::FacingClass) {
        let initial = body_facing.destination();
        self.barrel_facing.get_or_insert_with(|| {
            crate::sim::movement::FacingClass::with_rate_of(initial, &body_facing)
        });
    }

    pub(crate) fn set_owner_from_store(
        &mut self,
        owner: InternedId,
        _: crate::sim::entity_store::OwnerChangeAuthority,
    ) {
        self.owner = owner;
    }

    /// The Harvest FSM cursor of record, decoded from
    /// `MissionCom::handler_state`. `None` when the entity has no Miner
    /// component. An out-of-vocabulary cursor decodes as `SearchOre` (the
    /// zeroed handler state every mission transition writes) — the only
    /// writers are the FSM commit and the zeroing transitions, so anything
    /// else is a logic error surfaced by the dispatch-time debug assert.
    pub fn miner_state(
        &self,
        miner: Option<&crate::sim::miner::Miner>,
        mission: MissionCom,
    ) -> Option<crate::sim::miner::MinerState> {
        miner.map(|_| {
            crate::sim::miner::MinerState::from_cursor(mission.handler_state())
                .unwrap_or(crate::sim::miner::MinerState::SearchOre)
        })
    }

    /// The type's `Harvester=` (`+0xE0E`): a War or Chrono Miner, which runs
    /// the harvest and refinery dock missions. The Slave Miner carries a Miner
    /// component only as an order marker (`sim::slave_manager`), so it is not
    /// one.
    pub fn is_harvester(&self, miner: Option<&crate::sim::miner::Miner>) -> bool {
        miner.is_some_and(|miner| {
            matches!(
                miner.kind(),
                crate::sim::miner::MinerKind::War | crate::sim::miner::MinerKind::Chrono
            )
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_useless_for_test(&self) -> bool {
        self.is_useless()
    }

    /// The native Techno+3D0 useless latch read by Repair depots.
    pub(crate) fn is_useless(&self) -> bool {
        self.seldom.useless
    }

    /// Whether `house` spied this building's production (Ares
    /// DisplayProductionTo, `sim::spy_infiltration`).
    pub fn shows_production_to(&self, house: InternedId) -> bool {
        self.seldom.ares.display_production_to.contains(house)
    }

    /// Ares TechnoExt+9C. Gameplay and drawing read the same driver state.
    pub fn driver_killed(&self) -> bool {
        self.seldom.ares.vehicle_driver.killed()
    }

    /// `Mission_Harvest`'s two writes to Techno+3D0 (`0x0073E8FA`,
    /// `0x0073E925`). Other systems only read this shared Techno state.
    pub(crate) fn set_useless(&mut self, useless: bool) {
        self.seldom.useless = useless;
    }

    /// The committed mission read before the class's subsequent Ready/Commence
    /// checkpoint.
    #[inline]
    pub fn passive_acquire_mission(mission: MissionCom) -> MissionType {
        mission.known_current()
    }

    /// Construct after the owning world funnel has resolved the explicit
    /// `TechnoConstructorInit` capability. Kept inside `sim` so ordinary app,
    /// render, and diagnostic code cannot silently invent the native word.
    pub(in crate::sim) fn new_at_frame_from_constructor_word(
        stable_id: u64,
        native_unique_id: i32,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
        techno_ctor_random_word: u16,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        // Infantry spawn at sub-cell 2 (top of diamond) instead of cell center
        // so they don't overlap with other units at the same position.
        let (init_sub_x, init_sub_y) = if category == EntityCategory::Infantry {
            crate::util::lepton::subcell_lepton_offset(Some(2))
        } else {
            (
                crate::util::lepton::CELL_CENTER_LEPTON,
                crate::util::lepton::CELL_CENTER_LEPTON,
            )
        };
        let hot = crate::sim::entity_store::HotRow::constructed_with_facing(
            construction_frame,
            health.current(),
            facing,
        );
        let entity = Self {
            stable_id,
            position: Position::new(rx, ry, z, None, init_sub_x, init_sub_y),
            owner,
            type_ref,
            category,
            veterancy: crate::sim::combat::veterancy::Veterancy::new(veterancy),
            is_voxel,
            locomotor: None,
            navigation: NavigationState::at_frame(construction_frame),
            foot_speed: crate::sim::components::FootSpeedState::default(),
            keep_target_on_move: false,
            barrel_facing: None,
            building: {
                let mut building = Sparse::<BuildingPart>::default();
                if category == EntityCategory::Structure {
                    building.building_body = Some(Default::default());
                }
                building
            },
            building_art: Default::default(),
            unit_delivery_no_base: false,
            animation: None,
            stealth_ability: StealthAbility::default(),
            crash: crate::sim::world::CrashLatch::default(),
            bunker: Default::default(),
            infantry: if category == EntityCategory::Infantry {
                Some(crate::sim::infantry::InfantryRuntime::new())
            } else {
                None
            },
            mission_leaf: MissionLeafState::constructed(category, construction_frame as i32),
            drain: Sparse::default(),
            names_unread: NamesUnread::default(),
            seldom_fire_flags: 0,
            // A new object holds every rare state at its default. Its
            // paralysis clock is zeroed rather than anchored at this frame:
            // a zero-length clock has no time left, whatever its anchor.
            attachments: None,
            seldom: Box::new(Seldom {
                tracking_facts: Default::default(),
                house_tracking_latches: Default::default(),
                phobos_placement: Default::default(),
                wh_anim_remaining_creation_interval: Default::default(),
                #[cfg(feature = "debug-tools")]
                debug_log: None,
                door: crate::sim::door::DoorClass::at_frame(construction_frame),
                native_unique_id,
                useless: false,
                production_start_price: 0,
                ares: Sparse::default(),
                phobos_attach_effects: Sparse::default(),
                kratos_attach_effects: Sparse::default(),
                module_modifiers: None,
                techno_ctor_random_word,
                object_group: -1,
                local_control_group: None,
                discovery: Default::default(),
                suppress_deploy_voice: Default::default(),
                wire_rearm: Default::default(),
                barrel_elevation: crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT),
                unit_follower: None,
                is_unit_follower: false,
                initial_owner: owner,
                type_facts: crate::sim::world::TypeFacts::new(category),
                crate_multipliers: Sparse::default(),
                sight: crate::sim::vision::SightFacts::new(vision_range),
                sight_refresh_timers: crate::sim::vision::SightRefreshTimers::at_construction(
                    construction_frame,
                ),
                selection: Default::default(),
                in_logic_vector: Default::default(),
                mission_only: Default::default(),
                on_carryall: Default::default(),
                removal_facts: Default::default(),
                kill_record: Default::default(),
                distributed_fire: Sparse::default(),
                patrol_post: Default::default(),
                drop_credit: Default::default(),
                setter_force_reassign: Default::default(),
                chrono_warp_delay: Default::default(),
                warp_in_extra_delay: Default::default(),
                turret_selection: gunner::TurretSelection::constructed(),
                radio_contacts: Sparse::default(),
                tether: TetherSlot::default(),
                ai_sell_repair: Default::default(),
                radar_combat_flash: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                weapon_burst: Default::default(),
                tesla_charger: Default::default(),
                runtime_bridge_transition: Default::default(),
                slave: SlaveSlot::default(),
                mega_mission: Default::default(),
                disguise: Some(DisguiseRuntime::new(construction_frame)),
                spawn_owner_id: Default::default(),
                airstrike: Sparse::default(),
                mind_control: Default::default(),
                building_entry: Default::default(),
                ammo: None,
                ammo_reload_timer: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                // Infantry get sub-cell 2 (first distinct position) at spawn so
                // they don't all pile up at cell center when multiple are created.
                sub_cell: crate::sim::movement::foot_mark::InfantrySpot::new(
                    if category == EntityCategory::Infantry {
                        Some(2)
                    } else {
                        None
                    },
                ),
                crushable_facts: Default::default(),
                native_crush_immunity: Default::default(),
                display_type_override: Default::default(),
                capture_infantry_type_index: crate::sim::world::CapturedInfantryType::constructed(),
                idle_wander: Default::default(),
                nominal_survivor: false,
                deploy_attachment: Default::default(),
                mcv_deploy_pending: Default::default(),
                foot_retarget_after_stop: Default::default(),
                suspended_attack_target: Default::default(),
                base_defense_response: BaseDefenseResponseState::default(),
                spark_particle_system: ParticleSystemSlot::default(),
                fire_particle_system: ParticleSystemSlot::default(),
                railgun_particle_system: ParticleSystemSlot::default(),
                damage_smoke_system_id: Sparse::default(),
                transport_unload_keep_count: Default::default(),
                limpets: Default::default(),
                web: Default::default(),
                shield: None,
                auto_death_timer: Default::default(),
                should_be_dead: Default::default(),
                passenger_deletion_timer: Default::default(),
                phobos_revert_on_exit_latch: Default::default(),
            }),
        };
        (entity, hot)
    }

    /// Explicit zero-word constructor returning both cold entity and initial
    /// hot SoA row (for tests that need a non-zero initial facing).
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_with_hot_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        Self::new_at_frame_from_constructor_word(
            stable_id,
            0,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            construction_frame,
            0,
        )
    }

    /// Explicit zero-word constructor for tests that exercise construction
    /// frame anchoring without participating in gameplay RNG ownership.
    /// Returns `(GameEntity, HotRow)` so custom health and facing are preserved
    /// in the dense SoA columns.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        Self::new_at_frame_with_hot_for_test(
            stable_id,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            construction_frame,
        )
    }

    /// Explicit frame-zero constructor for tests that do not exercise
    /// construction-time Mission timer anchoring. Returns `(GameEntity, HotRow)`
    /// so custom health and facing are preserved in the dense SoA columns.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_zero_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        Self::new_at_frame_for_test(
            stable_id,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            0,
        )
    }

    /// ObjectClass `+0x8D` IsFallingDown. `ObjectClass::Paradrop`
    /// (`0x005F5940`) raises it at `0x005F5965`, and `ObjectClass::AI`
    /// clears it when the fall grounds (`0x005F3F86`).
    pub fn is_falling_down(&self) -> bool {
        self.fall().falling()
    }

    pub fn was_dropped_as_bomb(&self) -> bool {
        self.fall().dropped_as_bomb()
    }

    /// Phobos `TechnoExt::OnParachuted`. The landing hook reads and clears it.
    pub(crate) fn on_parachuted(&self) -> bool {
        self.fall().on_parachuted()
    }

    pub(crate) fn mark_on_parachuted(&mut self) {
        self.fall_mut().mark_on_parachuted();
    }

    pub(crate) fn take_on_parachuted(&mut self) -> bool {
        self.on_parachuted() && self.fall_mut().take_on_parachuted()
    }

    pub(crate) fn clear_dropped_as_bomb(&mut self) {
        if self.fall().dropped_as_bomb() {
            self.fall_mut().clear_bomb();
        }
    }

    pub(crate) fn fall_rate(&self) -> i32 {
        self.fall().rate()
    }

    /// Object+84: the retained attached-Anim flag consumed by ObjectAI5F3FB2.
    pub(crate) fn is_parachuted(&self) -> bool {
        self.fall().parachuted()
    }

    pub(crate) fn set_attached_anim_flag(&mut self, attached: bool) {
        if self.fall().parachuted() != attached {
            self.fall_mut().set_attached_anim_flag(attached);
        }
    }

    /// Object+88, the held canopy identity published by Paradrop5F5AF1.
    /// Presentation reads this identity with the object's other frame facts.
    pub fn parachute_animation(&self) -> Option<u64> {
        self.fall().parachute_animation()
    }

    /// Paradrop5F5AF1 publishes the new canopy at Object+88, through
    /// [`EntityStore::hold_parachute_animation`](crate::sim::entity_store::EntityStore::hold_parachute_animation).
    pub(in crate::sim) fn hold_parachute_animation(
        &mut self,
        animation: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.fall_mut().set_parachute_animation(Some(animation));
    }

    /// Paradrop without a constructed canopy leaves Object+88 empty.
    pub(crate) fn clear_parachute_animation(&mut self) {
        if self.fall().parachute_animation().is_some() {
            self.fall_mut().set_parachute_animation(None);
        }
    }

    pub(crate) fn parachute_animation_expired(&mut self, animation: u64) {
        if self.fall().parachute_animation() == Some(animation) {
            self.fall_mut().parachute_animation_expired(animation);
        }
    }

    /// Note that this entity may come to name another object in a field
    /// `Simulation::entity_expiry_holds` reads, and take the [`NameNote`]
    /// that field's writer requires.
    pub(crate) fn note_names(&mut self) -> NameNote {
        self.names_unread.0 = true;
        NameNote::from_entity_note()
    }

    /// Whether the entity was noted ([`Self::note_names`]) since the store
    /// last asked, without forgetting it.
    pub(crate) fn names_unread(&self) -> bool {
        self.names_unread.0
    }

    /// Whether the entity was noted ([`Self::note_names`]) since the store
    /// last asked, which forgets it.
    pub(crate) fn take_names_unread(
        &mut self,
        _: crate::sim::entity_store::UnreadNamesAuthority,
    ) -> bool {
        std::mem::replace(&mut self.names_unread.0, false)
    }

    /// The Anims held in the fields `Simulation::notify_anim_pointer_expired`
    /// clears when an Anim expires: Object+88's parachute (the owner's
    /// Detach710410 reaching5F6DA0), the Ares EMP sparkle, the Ares
    /// attached-effect Anims (10058770) and its ParasiteClass's grapple Anim
    /// (Anim4's holder announcement725A16..725A4C, PointerExpired
    /// 62A484..62A490). A field one of those callbacks compares must be
    /// named here and registered by [`EntityStore`](crate::sim::entity_store::EntityStore).
    pub(crate) fn held_anims(&self) -> impl Iterator<Item = u64> + '_ {
        [
            self.parachute_animation(),
            self.emp_sparkle(),
            self.parasite().class().and_then(|class| class.grapple_anim()),
        ]
        .into_iter()
        .flatten()
        .chain(self.attached_effect_anims())
    }

    /// Retail gamemd.exe TechnoClass::Detach710410, then
    /// ObjectClass::DetachParachute5F6DA0: owner+60 clears only matching
    /// retained Anim identities, before the child's owner reference clears.
    pub(crate) fn attached_anim_expired(&mut self, animation: u64) {
        self.expire_behind_anim(animation);
        self.drain.expire_anim(animation);
        self.seldom.mind_control.anim_pointer_expired(animation);
        self.expire_deploy_anim(animation);
        self.parachute_animation_expired(animation);
    }

    /// Paradrop5F5965 raises +8D. SetOwnerObject424C30 owns +84; Paradrop
    /// preserves the rate retained from any preceding fall.
    pub(crate) fn begin_parachute_fall(&mut self, z: i32) {
        self.position.put_z(z);
        self.fall_mut().begin_fall();
    }

    /// DropAsBomb5F416A/71 writes neither Location nor FallRate nor +84.
    pub fn begin_bomb_fall(&mut self) {
        self.fall_mut().begin_bomb();
    }

    /// Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:770`) sets
    /// `IsFallingDown` alone for an in-air non-jumpjet type change.
    pub(crate) fn begin_free_fall(&mut self) {
        self.fall_mut().begin_fall();
    }

    /// An `IsBomb` Foot's paradrop lands as a bomb (Ares 3.0 10047C60, hook
    /// 0x5F5ADD).
    pub(crate) fn mark_parachuted_bomb(&mut self) {
        self.fall_mut().mark_bomb();
    }

    /// CanMakeStuffUp drops a high paradropped infantryman as a bomb with
    /// FallRate 0 (Ares 3.0 100680F0, hook 0x55AFB3).
    pub(crate) fn drop_parachute_as_bomb(&mut self) {
        self.fall_mut().drop_parachute_as_bomb();
    }

    pub fn finish_fall(&mut self) {
        if self.fall().falling() {
            self.fall_mut().finish();
        }
    }

    /// FootClass::AI's +8D/+8E edge; true as a DropAsBomb fall starts.
    pub(crate) fn observe_falling_edge(&mut self) -> bool {
        if !self.fall().falling_edge_pending() {
            return false;
        }
        self.fall_mut().observe_falling_edge()
    }

    /// Whether [`Self::observe_falling_edge`] changes the edge byte.
    pub(crate) fn falling_edge_pending(&self) -> bool {
        self.fall().falling_edge_pending()
    }

    /// ObjectAI5F3FBC..3FFA updates even the grounding frame's rate. When
    /// Ares plays (`ares`, [`RuleSet::ares`]) it steps a Techno by its type's
    /// `FallRate.*` (10049BA0, hook 0x5F3FB2); any other object takes the
    /// stock step or Ares' by `ares_form` ([`RuleSet::ares_form`]).
    ///
    /// [`RuleSet::ares`]: crate::rules::ruleset::RuleSet::ares
    /// [`RuleSet::ares_form`]: crate::rules::ruleset::RuleSet::ares_form
    pub(crate) fn advance_fall_rate(
        &mut self,
        parachute_cap: i32,
        free_fall_cap: i32,
        object: Option<&crate::rules::object_type::ObjectType>,
        ares: bool,
        ares_form: bool,
    ) {
        if ares && let Some(object) = object {
            self.fall_mut().advance_techno_rate(
                object.techno_combat().fall_rate(),
                [parachute_cap, free_fall_cap],
            );
            return;
        }
        self.fall_mut()
            .advance_rate(parachute_cap, free_fall_cap, ares_form);
    }

    /// Put a fixture into a fall where it is, with a FallRate of 0.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_falling_down_for_test(&mut self, falling: bool) {
        self.fall_mut().set_falling_for_test(falling);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fall_rate_for_test(&mut self, rate: i32) {
        self.fall_mut().set_rate_for_test(rate);
    }

    /// Mark a live RadioClass-style contact with another entity.
    ///
    /// First-null slot insert: idempotent, and full slots deny without evicting
    /// (the receiver dock idiom). Slot order is hash-relevant and deterministic.
    /// `RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
    #[cfg(test)]
    pub fn mark_live_contact_with(&mut self, other_stable_id: u64) {
        let note = self.note_names();
        self.seldom.radio_contacts.admit(other_stable_id, note);
    }

    /// Whether this entity has a live RadioClass-style contact with another entity.
    /// `RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
    pub fn has_live_contact_with(&self, other_stable_id: u64) -> bool {
        self.seldom.radio_contacts.contains(other_stable_id)
    }

    /// Clear a live RadioClass-style contact with another entity (BREAK: nulls
    /// the slot in place, no compaction).
    /// `RadioClass+0xE4`/`+0xE8`, the contact slots; see the field.
    pub fn clear_live_contact_with(&mut self, other_stable_id: u64) {
        self.seldom.radio_contacts.remove(other_stable_id);
    }

    /// Runtime movement/path layer with Ground as the fallback.
    ///
    /// This is not the object-list selector, which is
    /// `occupancy::cell_list_layer_for_entity`.
    /// VERA-only: the layer cached on the locomotor, where gamemd asks the
    /// locomotor's `In_Which_Layer`; placements store it with OnBridge.
    pub fn movement_layer_or_ground(&self) -> crate::sim::movement::locomotor::MovementLayer {
        self.locomotor.as_ref().map_or(
            crate::sim::movement::locomotor::MovementLayer::Ground,
            |l| l.layer(),
        )
    }

    /// Create a minimal entity for testing. Fills sensible defaults for most fields.
    #[cfg(any(test, feature = "test-support"))]
    /// Create a minimal test entity with the given owner and type_ref strings.
    /// Uses a shared test interner via `test_intern()` for consistent IDs.
    pub fn test_default(stable_id: u64, type_ref: &str, owner: &str, rx: u16, ry: u16) -> Self {
        Self::test_default_of_category(stable_id, type_ref, owner, rx, ry, EntityCategory::Unit)
    }

    /// Construct the requested class before its private class state is installed.
    /// Tests must not turn a Unit into a Building by changing only `category`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_default_of_category(
        stable_id: u64,
        type_ref: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        category: EntityCategory,
    ) -> Self {
        Self::new_at_frame_zero_for_test(
            stable_id,
            rx,
            ry,
            0, // z = ground level
            0, // facing = north
            crate::sim::intern::test_intern(owner),
            Health::new(100),
            crate::sim::intern::test_intern(type_ref),
            category,
            0, // veterancy = rookie
            5, // vision_range = 5 cells
            true,
        )
        .0
    }

    /// Compute exact `seldom_fire_flags` from a loaded [`Seldom`] record.
    pub(super) fn compute_seldom_fire_flags(seldom: &Seldom) -> u8 {
        let mut flags = 0u8;
        if seldom.tether.partner().is_some() {
            flags |= SELDOM_FIRE_TETHER;
        }
        if seldom.slave.owner().is_some() {
            flags |= SELDOM_FIRE_SLAVE;
        }
        if seldom.fire_particle_system.system().is_some()
            || seldom.spark_particle_system.system().is_some()
            || seldom.railgun_particle_system.system().is_some()
        {
            flags |= SELDOM_FIRE_PARTICLES;
        }
        if seldom.ammo.as_ref().is_some_and(|a| a.current() != -1) {
            flags |= SELDOM_FIRE_AMMO;
        }
        if seldom.turret_selection.current_weapon_number() != 0 {
            flags |= SELDOM_FIRE_WEAPON_NUMBER;
        }
        if seldom.ares.ares_disable_weapons.start_frame() != crate::sim::timer::PAUSED_START_FRAME {
            flags |= SELDOM_FIRE_ARES_DISABLE_WEAPONS;
        }
        if seldom.phobos_attach_effects.stats.disable_weapons {
            flags |= SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS;
        }
        if seldom.module_modifiers.is_some() {
            flags |= SELDOM_FIRE_MODULE_MODIFIERS;
        }
        flags
    }

    #[inline]
    pub(super) fn effective_seldom_fire_flags(&self) -> u8 {
        self.seldom_fire_flags | test_seldom_fire_dirty_mask()
    }

    #[inline]
    pub(super) fn set_seldom_fire_flag(&mut self, bit: u8, active: bool) {
        if active {
            self.seldom_fire_flags |= bit;
        } else {
            self.seldom_fire_flags &= !bit;
        }
    }

    #[inline]
    fn refresh_particle_fire_flag(&mut self) {
        let any = self.seldom.fire_particle_system.system().is_some()
            || self.seldom.spark_particle_system.system().is_some()
            || self.seldom.railgun_particle_system.system().is_some();
        self.set_seldom_fire_flag(SELDOM_FIRE_PARTICLES, any);
    }

    /// True when every cached fire-error field inside `Box<Seldom>` is
    /// guaranteed to hold its default value, allowing callers to skip loading
    /// `Box<Seldom>` altogether.
    #[inline]
    pub(crate) fn seldom_fire_fields_all_default(&self) -> bool {
        let clear = self.effective_seldom_fire_flags() == 0;
        if clear {
            debug_assert_eq!(
                Self::compute_seldom_fire_flags(&self.seldom),
                0,
                "seldom_fire_flags == 0 disagreed with Box<Seldom> on entity {}",
                self.stable_id
            );
        }
        clear
    }

    /// Whether this entity is tethered, checking the cached flag before
    /// touching `Box<Seldom>`.
    #[inline]
    pub fn is_tethered(&self) -> bool {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_TETHER) == 0 {
            debug_assert!(self.seldom.tether.partner().is_none());
            return false;
        }
        self.seldom.tether.partner().is_some()
    }

    pub(crate) fn attach_tether(&mut self, partner: u64) {
        self.seldom.tether.inner.attach(partner);
        self.seldom_fire_flags |= SELDOM_FIRE_TETHER;
    }

    pub(crate) fn release_tether(&mut self) {
        self.seldom.tether.inner.release();
        self.seldom_fire_flags &= !SELDOM_FIRE_TETHER;
    }

    pub(crate) fn forget_tether(&mut self, expired: u64) {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_TETHER) == 0 {
            debug_assert!(self.seldom.tether.partner().is_none());
            return;
        }
        self.seldom.tether.inner.forget(expired);
        self.set_seldom_fire_flag(SELDOM_FIRE_TETHER, self.seldom.tether.partner().is_some());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tether_for_test(&mut self, partner: Option<u64>) {
        self.seldom.tether.inner.set_for_test(partner);
        self.set_seldom_fire_flag(SELDOM_FIRE_TETHER, partner.is_some());
    }

    /// Whether this entity is enslaved, checking the cached flag before
    /// touching `Box<Seldom>`.
    #[inline]
    pub fn is_enslaved(&self) -> bool {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_SLAVE) == 0 {
            debug_assert!(self.seldom.slave.owner().is_none());
            return false;
        }
        self.seldom.slave.owner().is_some()
    }

    pub(crate) fn set_slave_owner(&mut self, owner: Option<u64>) {
        self.seldom.slave.inner.set_owner(owner);
        self.set_seldom_fire_flag(SELDOM_FIRE_SLAVE, owner.is_some());
    }

    pub(crate) fn add_slave_bales(&mut self, bale: crate::sim::miner::CargoBale, amount: u16) {
        self.seldom.slave.inner.add_bales(bale, amount);
    }

    pub(crate) fn move_slave_bales_to(
        &mut self,
        load: &mut Vec<crate::sim::miner::CargoBale>,
        room: usize,
    ) {
        self.seldom.slave.inner.move_bales_to(load, room);
    }

    pub(crate) fn take_slave_cargo(&mut self) -> Vec<crate::sim::miner::CargoBale> {
        self.seldom.slave.inner.take_cargo()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_slave_for_test(&mut self, link: crate::sim::slave_manager::SlaveLink) {
        let enslaved = link.owner().is_some();
        *self.seldom.slave.inner = link;
        self.set_seldom_fire_flag(SELDOM_FIRE_SLAVE, enslaved);
    }

    /// Whether any attached fire/spark/railgun particle system is live,
    /// checking the cached flag before touching `Box<Seldom>`.
    #[inline]
    pub(crate) fn has_live_fire_particles(&self) -> bool {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PARTICLES) == 0 {
            debug_assert!(
                self.seldom.fire_particle_system.system().is_none()
                    && self.seldom.spark_particle_system.system().is_none()
                    && self.seldom.railgun_particle_system.system().is_none()
            );
            return false;
        }
        self.seldom.fire_particle_system.system().is_some()
            || self.seldom.spark_particle_system.system().is_some()
            || self.seldom.railgun_particle_system.system().is_some()
    }

    pub(crate) fn bind_fire_particle_system(&mut self, system: Option<u64>, note: NameNote) {
        self.seldom.fire_particle_system.inner.bind(system, note);
        self.refresh_particle_fire_flag();
    }

    pub(crate) fn bind_spark_particle_system(&mut self, system: Option<u64>, note: NameNote) {
        self.seldom.spark_particle_system.inner.bind(system, note);
        self.refresh_particle_fire_flag();
    }

    pub(crate) fn bind_railgun_particle_system(&mut self, system: Option<u64>, note: NameNote) {
        self.seldom.railgun_particle_system.inner.bind(system, note);
        self.refresh_particle_fire_flag();
    }

    pub(crate) fn forget_spark_particle_system(&mut self) {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PARTICLES) == 0 {
            debug_assert!(self.seldom.spark_particle_system.system().is_none());
            return;
        }
        self.seldom.spark_particle_system.inner.forget();
        self.refresh_particle_fire_flag();
    }

    pub(crate) fn forget_railgun_particle_system(&mut self) {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PARTICLES) == 0 {
            debug_assert!(self.seldom.railgun_particle_system.system().is_none());
            return;
        }
        self.seldom.railgun_particle_system.inner.forget();
        self.refresh_particle_fire_flag();
    }

    /// Ares DisableWeaponTimer read, preserving exact timer value for hashing.
    pub(crate) fn ares_disable_weapons(&self) -> crate::sim::timer::CdTimer {
        self.seldom.ares.ares_disable_weapons
    }

    /// Whether Ares DisableWeaponTimer is running with remaining time at `frame`,
    /// skipping `Box<Seldom>` when the timer has never been started.
    #[inline]
    pub(crate) fn ares_weapons_disabled(&self, frame: i32) -> bool {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_ARES_DISABLE_WEAPONS) == 0 {
            debug_assert_eq!(
                self.seldom.ares.ares_disable_weapons.start_frame(),
                crate::sim::timer::PAUSED_START_FRAME
            );
            return false;
        }
        let timer = self.seldom.ares.ares_disable_weapons;
        timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME && timer.remaining(frame) > 0
    }

    pub(crate) fn start_ares_disable_weapons(&mut self, frame: i32, duration: i32) {
        self.seldom
            .ares
            .ares_disable_weapons
            .start(frame, duration);
        self.set_seldom_fire_flag(
            SELDOM_FIRE_ARES_DISABLE_WEAPONS,
            self.seldom.ares.ares_disable_weapons.start_frame()
                != crate::sim::timer::PAUSED_START_FRAME,
        );
    }

    /// Active Wasm module modifiers, skipping `Box<Seldom>` when none exist.
    #[inline]
    pub(crate) fn module_modifiers(
        &self,
    ) -> Option<&crate::sim::ext_modules::modifiers::ModifierTerms> {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_MODULE_MODIFIERS) == 0 {
            debug_assert!(self.seldom.module_modifiers.is_none());
            return None;
        }
        self.seldom.module_modifiers.as_deref()
    }

    pub(crate) fn set_module_modifiers(
        &mut self,
        terms: Option<Box<crate::sim::ext_modules::modifiers::ModifierTerms>>,
    ) {
        self.set_seldom_fire_flag(SELDOM_FIRE_MODULE_MODIFIERS, terms.is_some());
        self.seldom.module_modifiers = terms;
    }

    /// The particle systems GetROF and FireAt test (`+0x304`, `+0x308`,
    /// `+0x314`) as they are linked now.
    #[inline]
    pub(crate) fn live_particles(&self) -> crate::sim::combat::rof::LiveParticles {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PARTICLES) == 0 {
            debug_assert!(
                self.seldom.spark_particle_system.system().is_none()
                    && self.seldom.fire_particle_system.system().is_none()
                    && self.seldom.railgun_particle_system.system().is_none()
            );
            return crate::sim::combat::rof::LiveParticles {
                spark: false,
                fire: false,
                railgun: false,
            };
        }
        crate::sim::combat::rof::LiveParticles {
            spark: self.seldom.spark_particle_system.system().is_some(),
            fire: self.seldom.fire_particle_system.system().is_some(),
            railgun: self.seldom.railgun_particle_system.system().is_some(),
        }
    }

    /// Release the Fire system link: Foot `Set_Destination_Internal` with a
    /// destination (`0x004D954B`, `navcom::publish_nav_com`), `Assign_Target` to a target the object
    /// cannot fire at (`0x006FCF61`) and the death arm of ReceiveDamage
    /// (`0x00702216`) each call the system's vt+0xF8, which only sets its
    /// done byte (`0x006301E0`), and clear `+0x304`. Only the system's own AI
    /// reads that byte, so the system applies the release there
    /// ([`crate::sim::particles::ParticleSystem::apply_fire_link_release`]).
    pub(crate) fn release_fire_particle_system(&mut self) {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PARTICLES) == 0 {
            debug_assert!(self.seldom.fire_particle_system.system().is_none());
            return;
        }
        self.seldom.fire_particle_system.inner.forget();
        self.refresh_particle_fire_flag();
    }

    /// Alive as per-object AI and unit firing evaluate it, joined with this
    /// entity's dense [`HotStatus`] and [`Health`] columns.
    #[inline]
    pub fn is_ai_alive_with(&self, status: HotStatus, health: Health) -> bool {
        status.is_ai_alive(health.is_alive(), self.crash.is_crashing())
    }

    /// Infantry522510's Doing27..30 deployment predicate. Undeploy31 already
    /// accepts destinations; Units retain their distinct deployment controller.
    pub fn is_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.infantry_deploy_doing()
        } else {
            self.mission_leaf.as_unit().is_some_and(|leaf| {
                leaf.deployed() != 0
                    || leaf.deploy_begin_active() != 0
                    || leaf.deploy_reverse_active() != 0
            })
        }
    }

    /// Native deployed state. Unit6E0 remains set during reverse animation;
    /// consumers needing the transition exclusion also read unit_deploying().
    pub fn is_fully_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (28..=30).contains(&leaf.doing()))
        } else {
            self.mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deployed() != 0)
        }
    }

    /// Infantry522510's deployment family, used by its weapon/mission and
    /// destination consumers. Undeploy31 is outside this native predicate.
    pub fn infantry_deploy_doing(&self) -> bool {
        self.category == EntityCategory::Infantry
            && self
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (27..=30).contains(&leaf.doing()))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_crush_immunity_for_test(&self) -> u8 {
        self.native_crush_immunity()
    }

    /// Techno `+0x2A4`; see [`CrushImmunity`].
    ///
    /// [`CrushImmunity`]: crate::sim::deploy::CrushImmunity
    pub(crate) fn native_crush_immunity(&self) -> u8 {
        self.seldom.native_crush_immunity.get()
    }

    /// A fixture infantryman's raw crush-immunity byte.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_infantry_deploy_crush_immunity(&mut self, raw: u8) {
        assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.native_crush_immunity = crate::sim::deploy::CrushImmunity::from_raw(raw);
    }

    /// Native Building+534 is0, independent of mission status and ready byte.
    pub fn in_construction_bstate(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.state() == 0)
    }

    /// The building's construction body for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn building_body_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::building_construction::BuildingBody> {
        self.building.building_body.as_mut()
    }

    /// Native Building+534 is Active (2), Begin_Mode's working body mode
    /// (`building_construction::BuildingBodyMode::Active`).
    pub fn in_active_bstate(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.state() == 2)
    }

    /// Whether [`Self::sample_building_health_for_power`] changes the sample.
    pub(crate) fn building_health_sample_changes(&self, health: Health) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .differs(health.current())
    }

    /// Compare actual health, publish the new sample and tell the host to
    /// invalidate the owning House's derived state.
    pub fn sample_building_health_for_power(&mut self, health: Health) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .sample(health.current())
    }

    /// A Building's reset at a successful ordinary Unlimbo (`0x00440D2D`).
    pub(crate) fn reset_building_health_sample_at_unlimbo(&mut self) {
        if self.category == EntityCategory::Structure {
            self.building.building_power_health_sample.reset();
        }
    }

    pub fn building_power_health_sample(&self) -> Option<i32> {
        (self.category == EntityCategory::Structure)
            .then_some(self.building.building_power_health_sample.get())
    }

    pub(crate) fn hash_building_health_sample(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(sample) = self.building_power_health_sample() {
            use std::hash::Hash;
            sample.hash(hasher);
        }
    }

    /// VERA-only: folds Techno `+0x338`, the captor's InfantryType index, into
    /// the state hash.
    pub(crate) fn hash_capture_infantry_type(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.seldom.capture_infantry_type_index.get().hash(hasher);
        if self.seldom.ares.vehicle_driver != Default::default() {
            b"ares-vehicle-driver-v1".hash(hasher);
            self.seldom.ares.vehicle_driver.hash(hasher);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    /// Ares ReloadAmount/EmptyReloadAmount (Ares.dll 10047A70, hook
    /// 0x6FB05B): Reload adds `EmptyReloadAmount` to an empty count, else
    /// `ReloadAmount`, capped by `Ammo=`; a negative amount stops at zero.
    #[test]
    fn ares_reload_adds_the_type_amounts() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n1=DRAIN\n[MTNK]\nAmmo=5\nReload=10\nReloadAmount=2\n\
             EmptyReloadAmount=4\n[DRAIN]\nAmmo=5\nReload=10\nReloadAmount=-3\n",
            ))
            .unwrap();
        let reload = |name: &str, from: i32| {
            let object = rules.object(name).unwrap();
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(from);
            entity.install_ammo_for_test(Some(ammo));
            entity.reload_techno_ammo(object, 0, rules.ares());
            entity.ammo().unwrap().current()
        };
        assert_eq!(
            (reload("MTNK", 0), reload("MTNK", 1), reload("MTNK", 4)),
            (4, 3, 5)
        );
        assert_eq!((reload("DRAIN", 4), reload("DRAIN", 2)), (1, 0));
    }

    /// StartReloading6FB080's `Reload + ReloadIncrement * q * q` with `q` the
    /// ammo count over `PipWrap=`: the overflowing pair (`i32::MIN` over -1)
    /// no longer panics, and an ordinary pair keeps IDIV's quotient.
    #[test]
    fn reload_duration_divides_by_pip_wrap_without_overflow() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=ODD\n1=WRAP\n\
                 [ODD]\nAmmo=5\nReload=10\nReloadIncrement=1\nPipWrap=-1\n\
                 [WRAP]\nAmmo=9\nReload=10\nReloadIncrement=1\nPipWrap=2\n",
            ))
            .unwrap();
        let duration = |name: &str, current: i32| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(current);
            entity.install_ammo_for_test(Some(ammo));
            entity.start_reloading_ammo(rules.object(name).unwrap(), 0);
            entity.seldom.ammo_reload_timer.remaining(0)
        };
        // i32::MIN wraps; MIN * MIN wraps to 0, so the clock runs Reload.
        assert_eq!(duration("ODD", i32::MIN), 10);
        // -7 / 2 truncates toward zero to -3: 10 + 9.
        assert_eq!(duration("WRAP", -7), 19);
    }

    fn native_cloak_fixture() -> &'static serde_json::Value {
        crate::test_fixture::json("tools/procedural_drawing_oracle/translucent_blitter_a.json")
    }

    #[test]
    fn visual_character_matches_original_executed_transition_controls() {
        let native = native_cloak_fixture();
        let rows = native["cloak_transition"].as_array().unwrap();
        assert_eq!(rows.len(), 256);
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
        for row in rows {
            let mut cloak = CloakRuntime::new(0);
            cloak.set_state_for_test(row["state"].as_i64().unwrap() as i32);
            cloak.set_depth_for_test(row["depth"].as_i64().unwrap() as u32);
            entity.install_cloak(Some(Box::new(cloak)));
            let owned = row["owned"].as_bool().unwrap();
            let query = if row["force"].as_bool().unwrap() {
                crate::sim::cloak_disguise::VisualCharacterQuery::sensor(false, false, false)
            } else {
                crate::sim::cloak_disguise::VisualCharacterQuery::screen(
                    true, false, false, false, false, false,
                )
            };
            assert_eq!(
                entity.visual_character(row["stage"].as_i64().unwrap() as i32, false, owned, query),
                row["character"].as_u64().unwrap() as u8,
                "native control {row}"
            );
        }
    }

    #[test]
    fn live_contacts_are_per_entity_and_idempotent() {
        let mut contacted = GameEntity::test_default(1, "MTNK", "Americans", 30, 40);
        let unrelated = GameEntity::test_default(2, "MTNK", "Americans", 31, 40);

        contacted.mark_live_contact_with(100);
        contacted.mark_live_contact_with(100);

        assert_eq!(contacted.seldom.radio_contacts.len(), 1); // idempotent — one slot used
        assert!(contacted.has_live_contact_with(100));
        assert!(!unrelated.has_live_contact_with(100));

        contacted.clear_live_contact_with(100);
        assert!(!contacted.has_live_contact_with(100));
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn lifecycle_authority_state_axes_are_independent() {
        use crate::sim::world::ObjectLifecycle;

        let mut e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        let mut status = HotStatus::default();
        assert_eq!(status.lifecycle(), ObjectLifecycle::default());
        assert!(!e.seldom.in_logic_vector.is_member());
        assert!(!e.seldom.removal_facts.dirty_rect_eligible());
        assert!(!e.seldom.kill_record.is_recorded());

        // Exercise every combination without deriving one fact from another.
        for bits in 0u8..64 {
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(bits & 0b00_0001 != 0);
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(bits & 0b00_0010 != 0);
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(bits & 0b00_0100 != 0);
            e.seldom.in_logic_vector.set_for_test(bits & 0b00_1000 != 0);
            status
                .death_mut_for_test()
                .set_dying_for_test(bits & 0b01_0000 != 0);
            let mut health = Health::new(0);
            health.set_for_test(if bits & 0b10_0000 != 0 { 1 } else { 0 });

            assert_eq!(status.is_object_alive(), bits & 0b00_0001 != 0);
            assert_eq!(status.in_limbo(), bits & 0b00_0010 != 0);
            assert_eq!(status.cell_marked(), bits & 0b00_0100 != 0);
            assert_eq!(e.seldom.in_logic_vector.is_member(), bits & 0b00_1000 != 0);
            assert_eq!(status.is_dying(), bits & 0b01_0000 != 0);
            assert_eq!(health.is_alive(), bits & 0b10_0000 != 0);
            assert_eq!(
                status.is_active(),
                status.lifecycle().object_alive() && !status.death().is_dying(),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod mission_shadow_tests {
    use super::*;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    #[test]
    fn mission_round_trips_through_serde() {
        let e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        let mut hot = crate::sim::entity_store::HotRow::constructed(0, 100);
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Attack),
                suspended: MissionId::NONE,
                queued: MissionId::from_known(MissionType::Guard),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 99,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        let wire = GameEntityWireRef::from_parts(&e, hot, 0);
        let json = serde_json::to_string(&wire).expect("serialize entity");
        assert!(
            json.contains("mission"),
            "mission must round-trip — present in serialized form"
        );
        let restored: GameEntityWire = serde_json::from_str(&json).expect("deserialize entity");
        let (_, restored_hot) = restored.into_parts();
        assert_eq!(
            restored_hot.mission().current(),
            MissionId::from_known(MissionType::Attack)
        );
        assert_eq!(
            restored_hot.mission().queued(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(restored_hot.mission().ai_counter(), 99);
    }
}

/// Phobos AttachEffect instances and their derived stat fold, kept out of line
/// in one sparse allocation (`Seldom::phobos_attach_effects`). Saves serialize
/// and deserialize transparently as [`crate::sim::attach_effect::AttachEffectList`];
/// the derived `stats` fold starts at default and is rebuilt on load.
#[derive(Debug, Clone, Default, PartialEq)]
struct PhobosAttachEffectState {
    list: crate::sim::attach_effect::AttachEffectList,
    stats: crate::sim::attach_effect::PhobosStatMultipliers,
}

impl crate::util::sparse::SparseDefault
    for crate::sim::kratos_attach_effect::KratosAeState
{
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::OnceLock<crate::sim::kratos_attach_effect::KratosAeState> =
            std::sync::OnceLock::new();
        DEFAULT.get_or_init(Default::default)
    }
}

impl crate::util::sparse::SparseDefault for PhobosAttachEffectState {
    fn sparse_default() -> &'static Self {
        static DEFAULT: PhobosAttachEffectState = PhobosAttachEffectState {
            list: crate::sim::attach_effect::AttachEffectList::empty(),
            stats: crate::sim::attach_effect::PhobosStatMultipliers::DEFAULT,
        };
        &DEFAULT
    }
}

impl serde::Serialize for PhobosAttachEffectState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.list.serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for PhobosAttachEffectState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let list = crate::sim::attach_effect::AttachEffectList::deserialize(deserializer)?;
        Ok(Self {
            list,
            stats: crate::sim::attach_effect::PhobosStatMultipliers::default(),
        })
    }
}

impl GameEntity {
    /// Phobos AttachEffect instances, in attach order. Presentation reads the
    /// list for animation draw offsets and tint; only `sim::attach_effect`
    /// writes it.
    pub fn phobos_attach_effects(&self) -> &crate::sim::attach_effect::AttachEffectList {
        &self.seldom.phobos_attach_effects.list
    }

    pub(crate) fn phobos_attach_effects_mut(
        &mut self,
    ) -> &mut crate::sim::attach_effect::AttachEffectList {
        &mut self.seldom.phobos_attach_effects.list
    }

    /// Take the instance list for an in-place pass without allocating when the
    /// entity carries no effects.
    pub(crate) fn take_phobos_attach_effects(
        &mut self,
    ) -> crate::sim::attach_effect::AttachEffectList {
        if !self.seldom.phobos_attach_effects.is_stored() {
            return crate::sim::attach_effect::AttachEffectList::default();
        }
        std::mem::take(&mut self.seldom.phobos_attach_effects.list)
    }

    /// Put the instance list back after a pass, releasing the sparse allocation
    /// when no effects remain.
    pub(crate) fn set_phobos_attach_effects(
        &mut self,
        list: crate::sim::attach_effect::AttachEffectList,
    ) {
        if list.is_empty() {
            self.seldom.phobos_attach_effects = Sparse::default();
            self.seldom_fire_flags &= !SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS;
        } else {
            self.seldom.phobos_attach_effects.list = list;
        }
    }

    /// The stat fold `sim::attach_effect` recomputes from the instance list
    /// every AI frame.
    pub(crate) fn phobos_stat_multipliers(
        &self,
    ) -> &crate::sim::attach_effect::PhobosStatMultipliers {
        &self.seldom.phobos_attach_effects.stats
    }

    /// `TechnoExt::RecalculateStatMultipliers` (Body.Update.cpp:1124): refolds
    /// the stat cache in place from this entity's own instance list, which each
    /// `sim::attach_effect` pass calls once it puts the list back.
    pub(crate) fn recalculate_phobos_stat_multipliers(
        &mut self,
        effects: &[crate::rules::attach_effect::AttachEffectType],
    ) {
        if self.seldom.phobos_attach_effects.list.is_empty() {
            self.seldom.phobos_attach_effects = Sparse::default();
            self.seldom_fire_flags &= !SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS;
        } else {
            let stats = self
                .seldom
                .phobos_attach_effects
                .list
                .stat_multipliers(effects);
            self.set_seldom_fire_flag(SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS, stats.disable_weapons);
            self.seldom.phobos_attach_effects.stats = stats;
        }
    }

    #[cfg(test)]
    pub(crate) fn phobos_attach_effects_is_stored(&self) -> bool {
        self.seldom.phobos_attach_effects.is_stored()
    }

    /// Kratos AttachEffect instances, delay timers and folded status cache.
    pub fn kratos_attach_effects(&self) -> &crate::sim::kratos_attach_effect::KratosAeState {
        &self.seldom.kratos_attach_effects
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_kratos_stand_link_for_test(
        &mut self,
        link: Option<crate::sim::kratos_attach_effect::KratosAeStandLink>,
    ) {
        let mut state = self.take_kratos_attach_effects();
        state.stand_link = link;
        self.set_kratos_attach_effects(state);
    }

    pub(crate) fn take_kratos_attach_effects(
        &mut self,
    ) -> crate::sim::kratos_attach_effect::KratosAeState {
        if !self.seldom.kratos_attach_effects.is_stored() {
            return crate::sim::kratos_attach_effect::KratosAeState::default();
        }
        std::mem::take(&mut *self.seldom.kratos_attach_effects)
    }

    pub(crate) fn set_kratos_attach_effects(
        &mut self,
        state: crate::sim::kratos_attach_effect::KratosAeState,
    ) {
        if state.is_empty() {
            self.clear_kratos_attach_effects();
        } else {
            self.seldom.kratos_attach_effects = Sparse::from_value(state);
        }
    }

    /// `TechnoStatus::AttackBeaconRecruited = true`.
    pub(crate) fn set_kratos_attack_beacon_recruited(&mut self, recruited: bool) {
        if !recruited && !self.seldom.kratos_attach_effects.is_stored() {
            return;
        }
        let mut state = self.take_kratos_attach_effects();
        state.attack_beacon_recruited = recruited;
        self.set_kratos_attach_effects(state);
    }

    /// `TechnoStatus::OnFire_AttackBeaconRecruit`: reads and clears the flag.
    pub(crate) fn take_kratos_attack_beacon_recruited(&mut self) -> bool {
        if !self.seldom.kratos_attach_effects.is_stored() {
            return false;
        }
        let mut state = self.take_kratos_attach_effects();
        let recruited = state.attack_beacon_recruited;
        state.attack_beacon_recruited = false;
        self.set_kratos_attach_effects(state);
        recruited
    }

    pub(crate) fn clear_kratos_attach_effects(&mut self) {
        self.seldom.kratos_attach_effects = Sparse::default();
    }

    pub fn kratos_ae_stats(&self) -> &crate::sim::kratos_attach_effect::KratosAeStats {
        &self.seldom.kratos_attach_effects.stats
    }

    /// A live Kratos effect drives future frames, so it joins the state hash;
    /// an entity with none contributes nothing.
    pub(crate) fn hash_kratos_attach_effects<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        if self.seldom.kratos_attach_effects.is_stored() {
            b"kratos-attach-effects-v1".hash(hasher);
            if let Ok(bytes) = serde_json::to_vec(&*self.seldom.kratos_attach_effects) {
                bytes.hash(hasher);
            }
        }
    }

    /// A live effect drives future frames, so it joins the state hash; an
    /// entity with none contributes nothing.
    pub(crate) fn hash_phobos_attach_effects<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        if !self.seldom.phobos_attach_effects.list.is_empty() {
            b"phobos-attach-effects-v1".hash(hasher);
            self.seldom.phobos_attach_effects.list.hash(hasher);
        }
    }
}

/// The derived AttachEffect stat factors. They default to identity when the
/// game's Phobos switch is off, so shared code paths need no feature gates.
impl GameEntity {
    /// The cached AttachEffect speed factor; identity with the switch off.
    pub(crate) fn phobos_speed_multiplier(&self) -> f64 {
        self.seldom.phobos_attach_effects.stats.speed * self.kratos_ae_stats().speed
    }

    /// The cached AttachEffect armor factor for the unrestricted effects.
    pub(crate) fn phobos_armor_multiplier(&self) -> f64 {
        self.seldom.phobos_attach_effects.stats.armor * self.kratos_ae_stats().armor
    }

    /// The cached AttachEffect ROF factor; identity with the switch off.
    pub(crate) fn phobos_rof_multiplier(&self) -> f64 {
        self.seldom.phobos_attach_effects.stats.rof * self.kratos_ae_stats().rof
    }

    /// `Cloakable` from the active AttachEffects; false with the switch off.
    pub(crate) fn phobos_cloakable(&self) -> bool {
        self.seldom.phobos_attach_effects.stats.cloakable || self.kratos_ae_stats().cloakable
    }

    /// `ForceDecloak` from the active AttachEffects; false with the switch off.
    pub(crate) fn phobos_force_decloak(&self) -> bool {
        self.seldom.phobos_attach_effects.stats.force_decloak
            || self.kratos_ae_stats().force_decloak
    }

    /// `Unkillable` from the active AttachEffects; false with the switch off.
    pub(crate) fn phobos_unkillable(&self) -> bool {
        self.seldom.phobos_attach_effects.stats.unkillable
    }

    /// `DisableWeapons` from the active AttachEffects; false with the switch
    /// off. Phobos `TechnoClass_GetFireError_DisableWeapons` (`0x6FC0C5`)
    /// answers Rearm while this is set.
    #[inline]
    pub(crate) fn phobos_disable_weapons(&self) -> bool {
        if (self.effective_seldom_fire_flags() & SELDOM_FIRE_PHOBOS_DISABLE_WEAPONS) == 0 {
            debug_assert!(!self.seldom.phobos_attach_effects.stats.disable_weapons);
            return self.kratos_ae_stats().disable_weapon;
        }
        self.seldom.phobos_attach_effects.stats.disable_weapons
            || self.kratos_ae_stats().disable_weapon
    }

    /// A Kratos AttachEffect freezes this object's movement/actions.
    #[inline]
    pub(crate) fn kratos_ae_frozen(&self) -> bool {
        self.seldom.kratos_attach_effects.is_stored() && self.kratos_ae_stats().freeze
    }
}

#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    /// The infantry state (fear, prone) a fixture reads.
    pub fn infantry_for_test(&self) -> Option<crate::sim::infantry::InfantryRuntime> {
        self.infantry
    }

    /// The infantry state a fixture stages.
    pub fn infantry_mut_for_test(&mut self) -> Option<&mut crate::sim::infantry::InfantryRuntime> {
        self.infantry.as_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_infantry_for_test(
        &mut self,
        infantry: Option<crate::sim::infantry::InfantryRuntime>,
    ) {
        self.infantry = infantry;
    }

    /// The scenario line's two recruitment bytes, as the authored object's
    /// construction stores them.
    pub fn author_recruitable_for_test(&mut self, recruitable_a: bool, recruitable_b: bool) {
        self.seldom
            .base_defense_response
            .author_recruitable(recruitable_a, recruitable_b)
    }

    /// The spotlight this carrier keeps, if any.
    pub fn building_light_for_test(&self) -> Option<u64> {
        self.building.building_light.light()
    }

    /// [`Self::firepower_multiplier`] for a fixture's assertion.
    pub fn firepower_multiplier_for_test(&self) -> crate::util::native_x87::NativeF64Bits {
        self.firepower_multiplier()
    }
}

/// Reads and writes of the object's rarely used state, for tests above this
/// crate.
#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    pub fn weapon_burst_for_test(&self) -> crate::sim::combat::burst::WeaponBurst {
        self.seldom.weapon_burst
    }

    pub fn set_weapon_burst_for_test(
        &mut self,
        burst: crate::sim::combat::burst::WeaponBurst,
    ) {
        self.seldom.weapon_burst = burst;
    }

    pub fn tesla_charger_for_test(&self) -> crate::sim::tesla_charging::TeslaCharger {
        self.seldom.tesla_charger
    }

    /// The House credited with killing this object.
    pub fn killer_for_test(&self) -> Option<crate::sim::intern::InternedId> {
        self.seldom.kill_record.killer()
    }

    pub fn should_enter_occupiable_for_test(&self) -> bool {
        self.seldom.building_entry.should_enter_occupiable()
    }

    pub fn base_defense_cooldown_for_test(&self) -> crate::sim::timer::CdTimer {
        self.seldom.base_defense_response.cooldown()
    }

    pub fn set_base_defense_recruitable_for_test(&mut self, a: bool, b: bool) {
        self.seldom
            .base_defense_response
            .set_recruitable_a_for_test(a);
        self.seldom
            .base_defense_response
            .set_recruitable_b_for_test(b);
    }

    pub fn set_base_defense_cooldown_for_test(&mut self, cooldown: crate::sim::timer::CdTimer) {
        self.seldom
            .base_defense_response
            .set_cooldown_for_test(cooldown);
    }

    pub fn set_crushable_for_test(&mut self, crushable: bool) {
        self.seldom
            .crushable_facts
            .set_crushable_for_test(crushable);
    }

    /// The flight attitude's approach toward `angle` (`Fly4CE2E5`).
    pub fn approach_flight_attitude_for_test(
        &mut self,
        distance: i32,
        slowdown: i32,
        angle: crate::util::fixed_math::SimFixed,
    ) {
        self.flight_attitude_mut().approach(distance, slowdown, angle);
    }

    pub fn install_infantry_for_test(
        &mut self,
        infantry: Option<crate::sim::infantry::InfantryRuntime>,
    ) {
        self.infantry = infantry;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingPart {
    pub fn pending_c4_detonation_for_test(&self) -> crate::sim::c4_plant::C4Detonation {
        self.pending_c4_detonation
    }

    pub fn building_powered_center_for_test(&self) -> crate::sim::powered_unit::PoweredCenter {
        self.building_powered_center
    }

    /// A closed gate, as a gate building's construction leaves it.
    pub fn install_gate_for_test(&mut self) {
        self.building_gate = Some(Default::default());
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Seldom {
    pub fn drop_credit_for_test(&self) -> &crate::sim::locomotor_lift::DropCredit {
        &self.drop_credit
    }

    pub fn drop_credit_mut_for_test(&mut self) -> &mut crate::sim::locomotor_lift::DropCredit {
        &mut self.drop_credit
    }

    pub fn sight_refresh_timers_for_test(&self) -> &crate::sim::vision::SightRefreshTimers {
        &self.sight_refresh_timers
    }

    pub fn sight_refresh_timers_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::vision::SightRefreshTimers {
        &mut self.sight_refresh_timers
    }

    pub fn ai_sell_repair_for_test(&self) -> &crate::sim::production::AiSellRepair {
        &self.ai_sell_repair
    }

    pub fn weapon_burst_for_test(&self) -> &crate::sim::combat::burst::WeaponBurst {
        &self.weapon_burst
    }

    pub fn weapon_burst_mut_for_test(&mut self) -> &mut crate::sim::combat::burst::WeaponBurst {
        &mut self.weapon_burst
    }

    pub fn sight_for_test(&self) -> &crate::sim::vision::SightFacts {
        &self.sight
    }

    pub fn sight_mut_for_test(&mut self) -> &mut crate::sim::vision::SightFacts {
        &mut self.sight
    }
}
