//! `VoxelAnimClass` — the flying VXL debris a vehicle or building throws when
//! it dies, and the meteors a scenario drops.
//!
//! gamemd-derived: constructor `0x007493B0`, AI `0x00749F30` (vtable `+0x5C`),
//! destructor `0x007499F0`. Each instance carries one `BounceClass` physics body
//! embedded at `+0xB0`; that half lives in [`crate::sim::bounce`].
//!
//! This is NOT `AnimClass` — that draws SHP sprites and is a separate hierarchy
//! sharing only `ObjectClass`.
//!
//! The store IS wired: `world::substrate.voxel_anims` owns it, the LogicVector
//! owns AI order through `ObjectKind::VoxelAnim`, and it folds into the state
//! hash and the snapshot. `VoxelAnimClass::DrawIt @ 0x00749B70` draws each
//! piece from the Air layer through
//! `app::presentation::instances::voxel_anims`, which reads the store through
//! [`Simulation::voxel_anims`](crate::sim::world::Simulation::voxel_anims) and
//! the tumble through [`BounceState::drawing_matrix`].
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, map/, util/ and the rest of sim/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::BTreeMap;

use glam::IVec3;
use serde::{Deserialize, Serialize};

use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::sim::bounce::BounceState;
use crate::sim::intern::InternedId;
use crate::sim::rng::{SimRng, abs_before_modulo};
use crate::sim::world::ObjectLifecycle;
use crate::util::native_x87::{NativeF64Bits, NativeX87Error, X87Chop53};

/// One live `VoxelAnimClass` instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoxelAnimObject {
    stable_id: u64,
    /// Abstract74944E ->410230: assigned before constructor launch RNG.
    /// Separate from the Rust stable handle and retained across save/load.
    native_unique_id: i32,
    type_id: VoxelAnimTypeId,
    /// `+0x140`, seeded from the type's `Duration=` (`+0x29C`) by the
    /// constructor. Ticks remaining. `VoxelAnimClass::AI @ 0x00749F30`
    /// decrements it while non-zero and runs the expiry arm once it is not
    /// positive.
    duration: i32,
    /// `+0x110`. Queued for removal; the AI deletes on its next visit.
    marked_for_deletion: bool,
    /// Owner house, or `None` — Bullet debris passes null; Techno death
    /// debris passes the dying object's house (VoxelAnim74941C).
    owner_house: Option<InternedId>,
    /// Object+9C: Unlimbo7494E9 keeps the input location. Flight74A949
    /// copies Bounce into it only after all contact callbacks finish.
    location: [i32; 3],
    /// Object5F65F0/5F4D30 retain a dead, limbo body until725C70.
    lifecycle: ObjectLifecycle,
    /// The embedded `BounceClass` at `+0xB0`.
    bounce: BounceState,
    /// `+0x108`: the type's `AttachedSystem=` (`+0x2FC`), which the
    /// constructor's tail builds (`0x007498A5..0x007498BD`, NULL included).
    /// The destructor (`0x00749A5F..0x00749A71`) then calls the system's
    /// vt+0xF8, which only sets its done byte (`0x006301E0`); the expiry
    /// announcement before it (`0x00749A11`) already did that through the
    /// system's PointerExpired (`0x0062FE90`), so VERA has nothing more to do.
    /// RESIDUAL: nothing clears `+0x108` when the system ends first, so
    /// gamemd's destructor and CRC (`0x0074AA63`) then read a freed system;
    /// VERA keeps the stale handle and reads nothing through it.
    attached_system: Option<u64>,
}

impl VoxelAnimObject {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_duration_for_test(&mut self, value: i32) {
        self.duration = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bounce_for_test(&mut self, value: BounceState) {
        self.bounce = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_location_for_test(&mut self, value: IVec3) {
        self.location = value.to_array();
    }

    pub const fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub const fn type_id(&self) -> VoxelAnimTypeId {
        self.type_id
    }

    pub const fn duration(&self) -> i32 {
        self.duration
    }

    pub const fn marked_for_deletion(&self) -> bool {
        self.marked_for_deletion
    }

    pub const fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    pub const fn bounce(&self) -> BounceState {
        self.bounce
    }

    pub const fn lifecycle(&self) -> ObjectLifecycle {
        self.lifecycle
    }

    /// The `+0x108` system handle, as the constructor stored it.
    pub(crate) const fn attached_system(&self) -> Option<u64> {
        self.attached_system
    }

    /// The constructor's store of its AttachedSystem result.
    pub(crate) fn bind_attached_system(&mut self, system: Option<u64>) {
        self.attached_system = system;
    }

    /// Only the shared lifecycle owner writes the private Object bytes.
    pub(crate) fn lifecycle_mut(&mut self) -> &mut ObjectLifecycle {
        &mut self.lifecycle
    }

    /// Constructor-assigned AbstractClass identity, separate from the stable handle.
    pub const fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    /// Retained Object.Location, in world leptons. VoxelAI749FA2/74A7EF
    /// queries this location; its effects read the independent Bounce body.
    pub fn world_coord(&self) -> IVec3 {
        IVec3::from_array(self.location)
    }

    /// VoxelAI749F67..749F9C: marked deletion precedes the wrapping timer
    /// decrement. The world owns the subsequent effects and callbacks.
    pub(crate) fn begin_ai_visit(&mut self) -> VoxelAnimAiStep {
        if self.marked_for_deletion {
            return VoxelAnimAiStep::Delete;
        }
        if self.duration != 0 {
            self.duration = self.duration.wrapping_sub(1);
        }
        if self.duration > 0 {
            VoxelAnimAiStep::Flight
        } else {
            VoxelAnimAiStep::Expire
        }
    }

    /// Reconstruct the trailer phase from the saved countdown. Meteors
    /// start with a shortened lifetime, so their phase includes that offset.
    pub(crate) fn trailer_due(&self, frame: u32, phobos: bool, lifetime: i32, delay: i32) -> bool {
        if !phobos {
            return frame.is_multiple_of(2);
        }
        let elapsed = lifetime.saturating_sub(self.duration);
        elapsed > 0 && (elapsed - 1) % delay.max(1) == 0
    }

    pub(crate) fn replace_bounce(&mut self, body: BounceState) {
        self.bounce = body;
    }

    /// Stopped74A7E4 / Water74A823 expire on the next AI visit.
    pub(crate) fn stop_flight(&mut self) {
        self.duration = 0;
    }

    /// SetLocation74A949 follows the synchronous contact receiver walk.
    pub(crate) fn finish_flight(&mut self) {
        self.location = self.bounce.position_leptons().to_array();
    }
}

/// VoxelAnim749F30's prefix decision, before any constructor or receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoxelAnimAiStep {
    Flight,
    Expire,
    Delete,
}

/// Runtime writes to shared VoxelAnimType+2F0 over immutable bound Rules.
/// Contact74A91B passes this field by address to each concrete receiver.
/// The sparse values follow that type across pieces, save/load and scene
/// retirement; the processed Rules owner resumes authority after transfer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VoxelTypeDamage {
    // Identity metadata follows the sole mutable value through retirement,
    // where the outgoing RuleSet is no longer available.
    changed: BTreeMap<VoxelAnimTypeId, (String, i32)>,
}

impl VoxelTypeDamage {
    pub(crate) fn get(&self, type_id: VoxelAnimTypeId, baseline: i32) -> i32 {
        self.changed
            .get(&type_id)
            .map_or(baseline, |(_, value)| *value)
    }

    pub(crate) fn set(&mut self, type_id: VoxelAnimTypeId, name: &str, value: i32, baseline: i32) {
        if value == baseline {
            self.changed.remove(&type_id);
        } else {
            self.changed
                .entry(type_id)
                .and_modify(|(stored_name, stored_value)| {
                    assert_eq!(
                        stored_name.as_str(),
                        name,
                        "Voxel type identity changed without rebinding"
                    );
                    *stored_value = value;
                })
                .or_insert_with(|| (name.to_owned(), value));
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (VoxelAnimTypeId, i32)> + '_ {
        self.changed.iter().map(|(&id, (_, value))| (id, *value))
    }

    pub(crate) fn identity_entries(
        &self,
    ) -> impl Iterator<Item = (VoxelAnimTypeId, &str, i32)> + '_ {
        self.changed
            .iter()
            .map(|(&id, (name, value))| (id, name.as_str(), *value))
    }

    pub(crate) fn take(&mut self) -> Vec<(String, i32)> {
        std::mem::take(&mut self.changed).into_values().collect()
    }
}

/// Deterministic store, keyed by the shared object id.
///
/// `BTreeMap` so the tick walk and the state hash see a fixed order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VoxelAnimStore(BTreeMap<u64, VoxelAnimObject>);

impl VoxelAnimStore {
    pub fn iter(&self) -> impl Iterator<Item = (&u64, &VoxelAnimObject)> + '_ {
        self.0.iter()
    }

    pub fn get(&self, id: u64) -> Option<&VoxelAnimObject> {
        self.0.get(&id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut VoxelAnimObject> {
        self.0.get_mut(&id)
    }

    pub fn contains_key(&self, id: u64) -> bool {
        self.0.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Insert an object whose identity the shared allocator already assigned.
    pub(crate) fn insert(&mut self, object: VoxelAnimObject) -> u64 {
        let id = object.stable_id;
        debug_assert_ne!(id, 0, "voxel anim requires an assigned stable id");
        self.0.insert(id, object);
        id
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<VoxelAnimObject> {
        self.0.remove(&id)
    }

    /// Logical UnInit of a Voxel piece: its shared Object life byte clears,
    /// but the retained row stays resolvable until the pending-delete drain.
    pub(crate) fn clear_object_alive(&mut self, id: u64) -> bool {
        let Some(piece) = self.0.get_mut(&id) else {
            return false;
        };
        piece.lifecycle_mut().clear_alive();
        true
    }

    /// Ids in store order, for a walk that mutates the store as it goes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ids(&self) -> Vec<u64> {
        self.0.keys().copied().collect()
    }
}

impl crate::sim::world::Simulation {
    /// Read-only access for presentation.
    pub fn voxel_anims(&self) -> &VoxelAnimStore {
        &self.substrate.voxel_anims
    }
}

/// The Z the constructor launches from: `GetCoords().Z + 10` (`0x0074950C`,
/// `ADD EAX, 0xa`).
const LAUNCH_Z_OFFSET_LEPTONS: i32 = 10;

/// The `1.0` at `0x007E1718` that both inclusive-range divisors add before the
/// `ftol` (`0x007495A8`, `0x0074960B`). It makes `MaxZVel`/`MaxAngularVelocity`
/// reachable, and it is what collapses `[TIRE]`'s 12deg..24deg spin band to a
/// divisor of 1 — the band is stored in RADIANS, so its width is 0.21.
const INCLUSIVE_RANGE_BIAS: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_0000_0000_0000);

/// The gravity `VoxelAnimClass::Constructor` hands `BounceClass::Init` as two
/// literal pushes: `0x60000000` / `0x3ff66666` (`0x00749651`, `0x0074964C`) —
/// the double `1.4`. It is NOT read from the type.
const DEBRIS_GRAVITY: NativeF64Bits = NativeF64Bits::from_bits(0x3ff6_6666_6000_0000);

/// `VoxelAnimClass::Constructor @ 0x007493B0`. The third native argument
/// is the owner House; trigger action 43 and meteor children pass null.
///
/// The `IsMeteor` arm (`0x00749668`..`0x0074981F`) takes the shared
/// [`meteor_launch`](crate::sim::bounce::meteor_launch) prefix from the Type
/// `Duration`, which it stores as the shortened countdown. Unlimbo
/// (`0x00749794`) places the object at the launch start, one raw draw
/// (`0x007497A5`) picks the spin like the ordinary arm's, and
/// `BounceClass::Init` starts at that start without the ordinary arm's +10.
/// Seven draws in all, like the ordinary arm.
///
/// The ordinary (non-`IsMeteor`) arm at `0x007494F0`..`0x00749663` is the
/// one a death's `DebrisTypes=` takes. Seven draws, in this exact order, all
/// on the shared scenario stream (`[0x00A8B230] + 0x218`):
/// - four `Random__Next()` at `0x0074951D`, `0x00749531`, `0x00749544`,
///   `0x00749559`, then
/// - three `RandomRanged(-0xFFFF, 0xFFFF)` inside [`BounceState::init`].
///
/// The four raw draws are taken up front and only then divided, so the divisors
/// are computed between the draws and the remainders. Reading the decompile's
/// variable order instead would pair the wrong draw with the wrong axis; the
/// pairing below is from the `FILD`/`FSUB`/`FSTP` ladder at
/// `0x0074958D`..`0x007495FA`:
/// - draw 1 -> the spin angle: `|d| % ftol(MaxAngularVelocity - MinAngularVelocity + 1.0) + MinAngularVelocity`
/// - draw 2 -> `Velocity.Z`: `|d| % ftol(MaxZVel - MinZVel + 1.0) + MinZVel`
/// - draw 3 -> `Velocity.Y`: `|d| % ftol(MaxXYVel + MaxXYVel) - MaxXYVel`
/// - draw 4 -> `Velocity.X`, same form as Y and the SAME divisor, which the
///   function saves in `[ESP+0x14]` rather than recomputing.
///
/// The velocity triple is written to the stack as `[X, Y, Z]` at `[ESP+0x1C]`,
/// `[ESP+0x20]`, `[ESP+0x24]` and that address is what `Init` receives, so the
/// Y component is the one from the THIRD draw even though its store comes last.
pub fn spawn_debris_piece(
    stable_id: u64,
    native_unique_id: i32,
    type_id: VoxelAnimTypeId,
    voxel_anim_type: &VoxelAnimType,
    owner_house: Option<InternedId>,
    origin: IVec3,
    rng: &mut SimRng,
) -> Result<VoxelAnimObject, NativeX87Error> {
    if voxel_anim_type.is_meteor {
        let launch = crate::sim::bounce::meteor_launch(
            origin,
            voxel_anim_type.duration,
            voxel_anim_type.min_z_vel,
            voxel_anim_type.max_xy_vel,
            rng,
        )?;
        let spin = spin_angle(voxel_anim_type, rng.next_u32())?;
        let bounce = BounceState::init(
            launch.start,
            voxel_anim_type.elasticity,
            DEBRIS_GRAVITY,
            NativeF64Bits::POSITIVE_ZERO,
            launch.velocity,
            spin,
            rng,
        )?;
        return Ok(VoxelAnimObject {
            stable_id,
            native_unique_id,
            type_id,
            duration: launch.duration,
            marked_for_deletion: false,
            owner_house,
            location: launch.start.to_array(),
            lifecycle: ObjectLifecycle::default(),
            bounce,
            attached_system: None,
        });
    }

    let start = IVec3::new(
        origin.x,
        origin.y,
        origin.z.wrapping_add(LAUNCH_Z_OFFSET_LEPTONS),
    );

    let angular_draw = rng.next_u32();
    let z_draw = rng.next_u32();
    let y_draw = rng.next_u32();
    let x_draw = rng.next_u32();

    let max_xy = X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?;
    let xy_divisor = X87Chop53::ftol_i64(X87Chop53::add(max_xy, max_xy))? as i32;
    let bias = X87Chop53::load_f64(INCLUSIVE_RANGE_BIAS)?;

    let velocity_y = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(y_draw, xy_divisor)),
        X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?,
    ))?;
    let z_divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(
            X87Chop53::load_f64(voxel_anim_type.max_z_vel)?,
            X87Chop53::load_f64(voxel_anim_type.min_z_vel)?,
        ),
        bias,
    ))? as i32;
    let velocity_z = X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(z_draw, z_divisor)),
        X87Chop53::load_f64(voxel_anim_type.min_z_vel)?,
    ))?;
    let velocity_x = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(x_draw, xy_divisor)),
        X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?,
    ))?;
    let rotation_angle_per_tick = spin_angle(voxel_anim_type, angular_draw)?;

    let bounce = BounceState::init(
        start,
        voxel_anim_type.elasticity,
        DEBRIS_GRAVITY,
        NativeF64Bits::POSITIVE_ZERO,
        [velocity_x, velocity_y, velocity_z],
        rotation_angle_per_tick,
        rng,
    )?;

    Ok(VoxelAnimObject {
        stable_id,
        native_unique_id,
        type_id,
        duration: voxel_anim_type.duration,
        marked_for_deletion: false,
        owner_house,
        location: origin.to_array(),
        lifecycle: ObjectLifecycle::default(),
        bounce,
        attached_system: None,
    })
}

/// Both constructor arms' spin (`0x007495FE..0x00749644`,
/// `0x007497AA..0x007497F6`): `|draw| % ftol(MaxAngularVelocity -
/// MinAngularVelocity + 1.0) + MinAngularVelocity`, stored as a double.
fn spin_angle(voxel_anim_type: &VoxelAnimType, draw: u32) -> Result<NativeF64Bits, NativeX87Error> {
    let divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(
            X87Chop53::load_f64(voxel_anim_type.max_angular_velocity)?,
            X87Chop53::load_f64(voxel_anim_type.min_angular_velocity)?,
        ),
        X87Chop53::load_f64(INCLUSIVE_RANGE_BIAS)?,
    ))? as i32;
    X87Chop53::store_f64(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(draw, divisor)),
        X87Chop53::load_f64(voxel_anim_type.min_angular_velocity)?,
    ))
}

/// Which list the SHP half of the death block draws its anim from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShpDebrisSource {
    /// `TechnoType+0x5C4` — the section's own `DebrisAnims=`.
    TypeDebrisAnims,
    /// `RulesClass+0x140` / `+0x14C` — `[General] MetallicDebris=`.
    RulesMetallicDebris,
    /// Phobos `WarheadTypeExt::DebrisAnims=` (resolved to existing
    /// AnimTypes), used by the warhead debris hook.
    WarheadDebrisAnims,
}

/// One `VoxelAnimClass` the death block asks the world to construct.
#[derive(Debug, Clone, PartialEq)]
pub struct VoxelDebrisSpawn {
    /// The complete constructor result, including both assigned identities;
    /// delayed fixture delivery only registers it, never allocates again.
    pub object: VoxelAnimObject,
    /// The type's `AttachedSystem=` and the constructor's input location
    /// (`[ebp+0xC]`, `0x0074982A`), where the constructor's tail builds that
    /// system. The meteor arm Unlimbos the anim at its launch start instead.
    pub attached_system: Option<(ParticleSystemTypeId, IVec3)>,
}

/// One SHP debris selection retained by a numeric comparison fixture.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShpDebrisSpawn {
    /// Index into the source list the row names.
    pub index: usize,
    pub source: ShpDebrisSource,
}

/// Shared SHP debris emission: the host constructs each selected piece before
/// the next Scenario pick, including constructor and Start callbacks.
pub trait ShpDebrisHost {
    fn rng(&mut self) -> &mut SimRng;
    fn construct_anim(
        &mut self,
        source: ShpDebrisSource,
        index: usize,
    ) -> Result<(), NativeX87Error>;

    /// Kratos `ExpandAnimsManager::PlayExpandDebirs` creates its metallic
    /// remainder at the raw `location` with the firing/dying house as owner.
    /// Numeric fixtures keep the stock `construct_anim` record; live hosts
    /// override this to use that coordinate and owner.
    fn construct_kratos_metallic(
        &mut self,
        index: usize,
        _owner_house: Option<InternedId>,
    ) -> Result<(), NativeX87Error> {
        self.construct_anim(ShpDebrisSource::RulesMetallicDebris, index)
    }
}

/// Shared typed debris construction. The host supplies each live origin and
/// completes identity allocation, numeric construction and world admission
/// before the next selector draw. Numeric fixtures provide explicit identities.
pub trait VoxelDebrisHost: ShpDebrisHost {
    fn voxel_origin(&self) -> IVec3;
    fn construct_voxel(
        &mut self,
        type_id: VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: IVec3,
    ) -> Result<(), NativeX87Error>;
}

/// Techno702291..7022C8 and Bullet469D0C..469D2F share this signed budget
/// request. The authored upper bound is decremented before RandomRanged;
/// max<=0 consumes nothing, and the RNG owner sorts/equal-tests the bounds.
pub(crate) fn debris_budget(minimum: i32, maximum: i32, rng: &mut SimRng) -> i32 {
    if maximum <= 0 {
        return 0;
    }
    rng.next_range_i32_inclusive(minimum, maximum - 1)
}

/// `0x702299`'s pool draw: `RandomRanged(MinDebris, MaxDebris)`, still behind
/// native's `MaxDebris > 0` gate at `0x00702291`.
pub(crate) fn debris_budget_phobos(minimum: i32, maximum: i32, rng: &mut SimRng) -> i32 {
    if maximum <= 0 {
        return 0;
    }
    rng.next_range_i32_inclusive(minimum, maximum)
}

/// Kratos `TechnoClass_Destroy_VxlDebris_Remap` (`0x702299` hook): negative
/// `MinDebris` becomes 0, `MaxDebris < MinDebris` becomes `MinDebris`, then
/// `RandomRanged(min, max)` including both ends.
pub(crate) fn debris_budget_kratos(minimum: i32, maximum: i32, rng: &mut SimRng) -> i32 {
    if maximum <= 0 {
        return 0;
    }
    let minimum = minimum.max(0);
    let maximum = maximum.max(minimum);
    rng.next_range_i32_inclusive(minimum, maximum)
}

/// Recovery bound for Kratos' weighted retry loop on malformed zero-capacity
/// lists; well-formed lists whose caps sum above `times` have spare capacity
/// and drain linearly in expectation.
const KRATOS_WEIGHTED_RECOVERY_CEILING: u64 = 1_000_000;

/// KratosPP v0.2.4 `ExpandAnimsManager::PlayExpandDebirs`
/// (`src/Ext/Common/ExpandAnimsManager.cpp`), shared by the techno-death hook
/// at `0x702299` and warhead-detection hook at `0x469D5C`.
///
/// Entries pair `DebrisTypes[i]` with `DebrisMaximums[i]` up to the shorter
/// list, keeping the raw Kratos `count` (including zero and negative values).
/// When the raw maximums sum at most `times`, every positive typed cap is
/// created first (same origin snapshot) and `times - sum` metallic pieces are
/// drawn uniformly from `[General] MetallicDebris=`; a negative cap therefore
/// increases that remainder. When the raw sum exceeds `times`, each piece
/// picks an entry whose weight is its positive maximum (one for a nonpositive
/// entry, as Kratos' `MakeTargetPad` does) over `RandomRanged(0, sum)`: the
/// inclusive top draw falls back to index 0, and a first hit on an entry
/// always creates one piece even when its cap is zero or negative; later hits
/// create until the raw cap is reached, otherwise they retry the same slot.
/// The retry ceiling and the remainder spillover bound keep malformed lists
/// from hanging.
pub(crate) fn kratos_play_expand_debris(
    times: i32,
    types: &[Option<VoxelAnimTypeId>],
    maximums: &[i32],
    metallic_debris_count: usize,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<(), NativeX87Error> {
    if times <= 0 {
        return Ok(());
    }
    // Kratos reads PlayExpandDebirs' location once before the whole loop;
    // every typed piece uses that same snapshot.
    let origin = host.voxel_origin();
    let entries = typed_debris_count(types.len(), maximums.len());
    let cached: Vec<(Option<VoxelAnimTypeId>, i32)> = (0..entries)
        .map(|index| (types[index], maximums[index]))
        .collect();
    let maximum_sum: i64 = cached.iter().map(|&(_, maximum)| i64::from(maximum)).sum();
    if maximum_sum <= i64::from(times) {
        for &(type_id, maximum) in &cached {
            if let Some(type_id) = type_id {
                for _ in 0..maximum.max(0) {
                    host.construct_voxel(type_id, owner_house, origin)?;
                }
            }
        }
        // Raw negative caps can inflate `times - sum`; cap only that spillover
        // so well-formed remainders keep their exact count.
        let remaining = (i64::from(times) - maximum_sum).clamp(
            0,
            i64::from(times) + i64::from(DEBRIS_LOOP_ITERATION_CEILING),
        );
        if remaining > 0 && metallic_debris_count > 0 {
            for _ in 0..remaining {
                let index = host
                    .rng()
                    .next_range_i32_inclusive(0, metallic_debris_count as i32 - 1)
                    as usize;
                host.construct_kratos_metallic(index, owner_house)?;
            }
        }
        return Ok(());
    }

    let weights: Vec<i64> = cached
        .iter()
        .map(|&(_, maximum)| if maximum > 0 { i64::from(maximum) } else { 1 })
        .collect();
    let total_weight: i64 = weights.iter().sum();
    let draw_high = i32::try_from(total_weight).unwrap_or(i32::MAX);
    let mut seen = vec![false; cached.len()];
    let mut marks = vec![0i32; cached.len()];
    let mut spawned = 0i32;
    let mut attempts = 0u64;
    while spawned < times {
        if attempts >= KRATOS_WEIGHTED_RECOVERY_CEILING {
            break;
        }
        attempts += 1;
        let draw = i64::from(host.rng().next_range_i32_inclusive(0, draw_high));
        let mut start = 0i64;
        let mut selected = 0usize;
        for (index, &weight) in weights.iter().enumerate() {
            let end = start + weight;
            if draw >= start && draw < end {
                selected = index;
                break;
            }
            start = end;
        }
        let (type_id, maximum) = cached[selected];
        let spawn = if !seen[selected] {
            // Kratos pushes the index and spawns on the first hit without
            // comparing against `cache.count` (`ExpandAnimsManager.cpp:154-175`).
            seen[selected] = true;
            marks[selected] = 1;
            true
        } else if marks[selected] < maximum {
            marks[selected] = marks[selected].saturating_add(1);
            true
        } else {
            false
        };
        if spawn {
            if let Some(type_id) = type_id {
                host.construct_voxel(type_id, owner_house, origin)?;
            }
            spawned += 1;
        }
    }
    Ok(())
}

/// Ordered list-pick/constructor loop shared by Techno702403..70256C and
/// Bullet469E34..469EB4. List resolution belongs to the host; a constructor
/// finishes, with all its RNG/identity/Logic effects, before the next pick.
pub(crate) fn throw_shp_debris(
    pieces: i32,
    source: ShpDebrisSource,
    list_count: usize,
    host: &mut impl ShpDebrisHost,
) -> Result<(), NativeX87Error> {
    for _ in 0..pieces.max(0) {
        let index = host
            .rng()
            .next_range_i32_inclusive(0, list_count as i32 - 1) as usize;
        host.construct_anim(source, index)?;
    }
    Ok(())
}

/// Everything a numeric fixture selects. The live host admits pieces inline
/// without retaining a second, unused collection.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeathDebris {
    pub voxels: Vec<VoxelDebrisSpawn>,
    pub anims: Vec<ShpDebrisSpawn>,
}

#[cfg(any(test, feature = "test-support"))]
impl DeathDebris {
    pub fn is_empty(&self) -> bool {
        self.voxels.is_empty() && self.anims.is_empty()
    }
}

/// The inputs the debris block reads off the dying object's `TechnoTypeClass`.
pub struct DebrisTypeData<'a> {
    /// `+0x5BC`.
    pub max_debris: i32,
    /// `+0x5C0`.
    pub min_debris: i32,
    /// `+0x314` vector, count at `+0x324`. Resolved entries in list order; an
    /// entry naming a `[VoxelAnims]` section that does not exist is `None`.
    /// Native resolves the names once at rules-load time and stores pointers,
    /// so an unresolvable name would be a null slot there too
    /// (`RuleSet::object_debris_types`).
    pub debris_types: &'a [Option<VoxelAnimTypeId>],
    /// `+0x330` vector, positionally paired with `debris_types`.
    pub debris_maximums: &'a [i32],
    /// Phobos `TechnoTypeExt::DebrisMinimums`, positionally paired with
    /// `debris_maximums`. An index past the end repeats the last entry, and an
    /// empty list means 0, as `0x702299`'s replacement reads it.
    pub debris_minimums: &'a [i32],
    /// Phobos `TechnoTypeExt::DebrisTypes_Limit`: after one full pass over the
    /// typed list the block ends instead of restarting it. `None` follows the
    /// extension's default, `min(DebrisTypes.Count, DebrisMaximums.Count) > 1`.
    pub debris_types_limit: Option<bool>,
    /// The Phobos switch: with it on, the typed block is `0x702299`'s
    /// replacement (`src/Misc/Hooks.BugFixes.cpp`), not the stock selector.
    pub phobos: bool,
    /// Phobos `0x702299`'s first line (`Hooks.BugFixes.cpp:149`): a techno
    /// still held by a transport skips the whole block, RNG included.
    pub transported: bool,
    /// `+0x5C4` vector, count at `+0x5D4`.
    pub debris_anim_count: usize,
    /// `RulesClass+0x14C`.
    pub metallic_debris_count: usize,
    /// Kratos `[AudioVisual] AllowMakeVoxelDebrisByKratos=` with Kratos on:
    /// both `0x702299` and `0x469D5C` hand voxel selection to
    /// `kratos_play_expand_debris`.
    pub kratos: bool,
}

/// Recovery bound only for malformed or non-draining lists. Missing entries
/// read outside native storage, divisor0 faults, and all-zero maxima spin.
/// These authored inputs retain VERA's prior recovery, not native equivalence.
/// Well-formed lists with a positive usable maximum have NO iteration limit:
/// any number of zero picks must precede the eventual native budget drainage.
const DEBRIS_LOOP_ITERATION_CEILING: u32 = 4096;

/// Techno7022EC..7023DF and Bullet469D5C..469E12 share this cycling
/// typed selector. A selected constructor finishes synchronously before the
/// next selector, with the origin queried separately for every piece.
pub(crate) fn throw_typed_debris(
    mut budget: i32,
    types: &[Option<VoxelAnimTypeId>],
    maximums: &[i32],
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<i32, NativeX87Error> {
    if !types.is_empty() && budget > 0 {
        let mut well_formed = true;
        let mut can_drain = false;
        for (index, entry) in types.iter().enumerate() {
            well_formed &= entry.is_some();
            match maximums.get(index).copied() {
                Some(maximum) if (0..i32::MAX).contains(&maximum) => {
                    can_drain |= maximum > 0;
                }
                _ => well_formed = false,
            }
        }
        let bounded_recovery = !well_formed || !can_drain;
        let mut index = 0usize;
        let mut iterations = 0u32;
        loop {
            // VERA-internal, gamemd equivalent UNCHECKED: a `DebrisMaximums`
            // entry this list does not have is treated as 0, where native reads
            // past the vector's end. Stock authors the two lists at equal
            // length — 36 sections, each `DebrisTypes=TIRE` with one maximum —
            // so this is unreachable in stock.
            let maximum = maximums.get(index).copied().unwrap_or(0);
            // VERA-internal, gamemd equivalent UNCHECKED: the `.max(1)` floor.
            // Native computes the divisor as `INC ECX` over the raw entry and
            // divides with `IDIV ECX` at `0x00702339`, so a `DebrisMaximums=-1`
            // entry faults there. Every stock `DebrisMaximums=` line is 4 or 6,
            // so only a modded rules file reaches the floor.
            let divisor = maximum.saturating_add(1).max(1);
            let mut count = abs_before_modulo(host.rng().next_u32(), divisor);
            if count >= budget {
                count = budget;
            }
            if count > 0
                && let Some(type_id) = types[index]
            {
                for _ in 0..count {
                    let origin = host.voxel_origin();
                    host.construct_voxel(type_id, owner_house, origin)?;
                }
            }
            budget = budget.wrapping_sub(count);
            index += 1;
            if index >= types.len() {
                index = 0;
            }
            if budget <= 0 {
                break;
            }
            if bounded_recovery {
                iterations += 1;
                if iterations >= DEBRIS_LOOP_ITERATION_CEILING {
                    break;
                }
            }
        }
    }

    Ok(budget)
}

/// Phobos `AnimExt::HandleDebrisImpact`'s splash index rule, applied to
/// whichever list the type or the `[CombatDamage] SplashList=` fallback
/// supplies: `SplashAnims.PickRandom=yes` draws `RandomRanged(0, len - 1)`,
/// otherwise water plays index 0 and a meteor the last entry. Stock
/// `0x74A035..099` and `0x74A13E..1C0` use the same two positions.
pub(crate) fn pick_anim_index(
    len: usize,
    pick_random: bool,
    prefer_last: bool,
    rng: &mut SimRng,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if pick_random {
        return Some(rng.next_range_i32_inclusive(0, len as i32 - 1) as usize);
    }
    Some(if prefer_last { len - 1 } else { 0 })
}

/// `0x702299`'s replacement (`src/Misc/Hooks.BugFixes.cpp`): Phobos owns the
/// whole typed debris block, and `DebrisTypes.Limit=` only chooses whether a
/// finished pass restarts. Per entry it draws
/// `RandomRanged(min, max(maximum, 1))` — the bounds are not sorted by the
/// caller, so an authored floor above the cap still spans them — clamps the
/// draw to what is left of the pool, and stops the block the moment the pool
/// is spent. `DebrisMinimums` repeats its last entry for the indices past it.
pub(crate) fn throw_typed_debris_phobos(
    mut budget: i32,
    types: &[Option<VoxelAnimTypeId>],
    maximums: &[i32],
    minimums: &[i32],
    limit: bool,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<i32, NativeX87Error> {
    let entries = typed_debris_count(types.len(), maximums.len());
    if entries == 0 || budget <= 0 {
        return Ok(budget);
    }
    let mut index = 0usize;
    let mut iterations = 0u32;
    while budget > 0 {
        // Phobos' block is `while (true)` over `RandomRanged(min, max(max, 1))`
        // with no ceiling, so a list whose entries can all draw 0 spins there.
        // VERA keeps its recovery bound: an authored `DebrisMaximums` entry of
        // 0 or less still draws over `0..=1`, so this only stops a stream that
        // would never drain.
        if iterations >= DEBRIS_LOOP_ITERATION_CEILING {
            break;
        }
        iterations += 1;
        let maximum = maximums[index].max(1);
        let minimum = match minimums.len() {
            0 => 0,
            len => minimums[index.min(len - 1)].max(0),
        };
        // `Random__RandomRanged` sorts reversed bounds and consumes no draw
        // when they coincide; the draw precedes the pool clamp, as native does.
        let mut count = host.rng().next_range_i32_inclusive(minimum, maximum);
        if count > budget {
            count = budget;
        }
        if count > 0
            && let Some(type_id) = types[index]
        {
            for _ in 0..count {
                let origin = host.voxel_origin();
                host.construct_voxel(type_id, owner_house, origin)?;
            }
        }
        budget = budget.wrapping_sub(count);
        // Native returns as soon as the pool is spent, which also skips the
        // SHP arms; a finished pass either restarts or ends the block.
        if budget <= 0 {
            return Ok(0);
        }
        index += 1;
        if index < entries {
            continue;
        }
        if limit {
            break;
        }
        index = 0;
    }

    Ok(budget)
}

/// `min(DebrisTypes.Count, DebrisMaximums.Count)`: the entries both lists
/// carry, which is what `0x702299` walks and what its `limit` default counts.
pub(crate) const fn typed_debris_count(types: usize, maximums: usize) -> usize {
    if types < maximums { types } else { maximums }
}

/// The whole debris block of `TechnoClass::ReceiveDamage @ 0x00701900`, read
/// from the disassembly at `0x00702281`..`0x0070256C`.
///
/// The gates and the draws, in native order:
/// 1. A water skip that ordinary deaths never reach. `CMP [cell+0xEC], 2 /
///    JZ 0x00702672` at `0x00702274` does suppress the whole block, RNG
///    included, but reaching it needs BOTH `vtable+0x1C8 <= 0xA` and the
///    object's `+0x8F` byte SET (`0x0070223D`, whose `JZ` on a clear byte
///    jumps forward into the block). `+0x8F` is 0 from
///    `ObjectClass::Constructor @ 0x005F3981` and is set only by
///    `ObjectClass::DropIn @ 0x005F4171`, so only an object still falling from
///    a drop-in can take the skip. This function models the byte as clear and
///    never suppresses. VERA does have a paradrop descent, but it carries
///    infantry only ([`crate::sim::superweapon::paradrop`]) and no stock
///    `[InfantryTypes]` section authors a positive `MaxDebris=` — 0 of the 65 —
///    so nothing VERA drops in survives step 2 even with the byte set.
/// 2. `TechnoType+0x5BC` (`MaxDebris`) must be positive (`0x00702291`). Below
///    that the block is skipped whole and the shared stream is untouched.
/// 3. `budget = RandomRanged(MinDebris, MaxDebris - 1)` at `0x007022C8`. The
///    `DEC EDI` at `0x007022AD` is why the top is one BELOW `MaxDebris`, so
///    `MaxDebris=1` can only ever yield the `MinDebris` end. 167 of the 439
///    stock sections gamemd sees authoring `MaxDebris=` author no `MinDebris=`
///    (84 of the 356 that throw), so their budget is
///    `RandomRanged(0, MaxDebris - 1)` and can come out zero. Every stock
///    `MinDebris=` is spelled exactly, so only the `MaxDebris=` half of these
///    two figures ever depended on the case basis; a folding read would have
///    counted 184 of 456 and 101 of 373 instead.
/// 4. The voxel loop, entered only when `DebrisTypes.Count > 0` (`+0x324`,
///    `0x007022EA`) AND `budget > 0` (`0x007022F8`). Per iteration:
///    - one `Random__Next()` at `0x0070232B`, then
///      `count = |next| % (DebrisMaximums[index] + 1)` (`0x00702339`);
///    - `if (count >= budget) count = budget` (`0x0070233B`);
///    - `count` constructions of `DebrisTypes[index]`, each taking the seven
///      draws in [`spawn_debris_piece`];
///    - **`budget -= count`** — `SUB EBX,EAX` at `0x007023B5`, with `EBX`
///      reloaded from `[ESP+0x14]` at `0x007023A7` because the spawn loop's
///      `MOV EBX,EAX` at `0x0070235B` clobbers it. The budget is a POOL THAT
///      DRAINS, not a per-entry cap;
///    - `index += 1`, wrapping to 0 once it reaches `DebrisTypes.Count`
///      (`0x007023D3`), and the loop repeats while `budget > 0`
///      (`0x007023DF`). So a type with two debris entries cycles the list until
///      the pool is spent, and the total thrown is exactly the budget.
/// 5. The SHP arms, on whatever budget survives. Since step 4 exits only at
///    `budget <= 0`, a type that lists `DebrisTypes=` never reaches them:
///    - `DebrisAnims.Count > 0` (`+0x5D4`, `0x007023FC`) and `budget > 0`:
///      `budget` anims, each taking one `RandomRanged(0, count - 1)` at
///      `0x00702473`;
///    - otherwise `DebrisTypes.Count == 0` (`0x007024D2`) and `budget > 0`:
///      `budget` anims from `[General] MetallicDebris=`, each taking one
///      `RandomRanged(0, RulesClass+0x14C - 1)` at `0x0070253A`.
///
/// That last arm is the one players see most. Of the 439 stock sections gamemd
/// sees authoring `MaxDebris=`, 83 author `MaxDebris=0` and stop at step 2; of
/// the 356 that throw, 158 carry `MaxDebris=` alone and land on `[General]
/// MetallicDebris=`, 166 carry their own `DebrisAnims=`, and 32 name
/// `DebrisTypes=` (all `TIRE`). The three sets do not overlap.
///
/// Those are section counts. Only 155 of the 158 are registered TechnoTypes
/// that can reach this function: `[TRexWH]` and `[Smashing]` are warheads
/// (`[Warheads] 101=`/`86=`), whose `MaxDebris=` is read into the warhead by
/// `WarheadTypeClass::ReadINI @ 0x0075D590` (the key at `0x0075DA95`) rather
/// than into `TechnoType+0x5BC` by `TechnoTypeClass::ReadINI @ 0x00712170`
/// (the key at `0x0071258E`), and `[UFO]` is a building-shaped section in no
/// type registry, as is `[CAIRFGL]` among the 83 zeros. `[BuildingTypes]` also
/// names `NAPSYA` twice, so a registry walk counts 156 where find-or-allocate
/// yields 155. The 155 break down as 18 `[VehicleTypes]`, 11 `[AircraftTypes]`
/// and 126 `[BuildingTypes]`.
///
/// The counting basis, stated because every figure above depends on it.
/// gamemd's `INIClass` CRCs the raw bytes of the key on both the store and the
/// lookup side and compares 32-bit integers only, with no folding instruction
/// anywhere on the path, so `MaxDebris=` and `Maxdebris=` are different
/// entries in retail. 17 stock `[VehicleTypes]` spell it `Maxdebris=3` —
/// `APOC BFRT CMON FV HORV HTK HTNK LCRF LTNK MIND SAPC SREF TELE TTNK UTNK V3
/// YTNK` — and gamemd gives all 17 the `TechnoTypeClass` constructor default
/// of 0, so the Rhino, the Apocalypse, the Prism Tank, the Battle Fortress and
/// the IFV throw NO death debris in retail. 14 of the 17 are buildable;
/// `CMON`, `HORV` and `UTNK` are `TechLevel=-1`. The three miners a player
/// actually builds — `[HARV]`, `[CMIN]`, `[SMIN]` — spell `MaxDebris` exactly
/// and keep their tyres; it is `HORV` and `CMON`, the unbuildable duplicates
/// that share their `Name=`, that lose them. 13 of the 17 sit on the metallic
/// arm and 4 (`CMON`, `FV`, `HORV`, `HTK`) author `DebrisTypes=TIRE` and would
/// have sat on the voxel one.
///
/// `ObjectType::from_ini_section` reads the key case-exactly, so VERA lands on
/// the counts above and takes no draw for those 17. The gate is the only one:
/// `MaxDebris <= 0` at `0x00702293` jumps clear of both arms and the metallic
/// fallback to `0x00702572`, so there is no other path a mis-spelled type
/// falls back to. The warhead-side producer is separate and unaffected —
/// `BulletClass::DetonateAtCoord @ 0x00469D0C` gates on the WARHEAD's
/// `+0x1C4`, and only `[Smashing]` and `[TRexWH]` author it in stock.
pub fn throw_death_debris(
    data: &DebrisTypeData<'_>,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<(), NativeX87Error> {
    // Phobos `Hooks.BugFixes.cpp:149`: `if (pThis->Transporter) return
    // SkipGameCode;` — a techno still inside its transport reaches nothing
    // below, so it neither throws debris nor advances the shared stream.
    if data.phobos && data.transported {
        return Ok(());
    }
    if data.kratos {
        let times = debris_budget_kratos(data.min_debris, data.max_debris, host.rng());
        if times > 0 {
            return throw_death_debris_kratos(times, data, owner_house, host);
        }
        // Kratos' `0x702299` hook returns 0 for a zero draw, replaying the
        // original block (which draws its own stock `Min..=Max-1` budget).
    }
    // `Random__RandomRanged` sorts reversed bounds and consumes no draw when
    // they coincide; `next_range_i32_inclusive` models that helper directly.
    // The signed form is what native computes: `DEC EDI` at `0x007022AD` puts
    // the top at `MaxDebris - 1`, which `MinDebris` can sit on or above, and an
    // unsigned read of an inverted span would invent a huge one instead of
    // letting the helper sort it. No stock section goes above the top — 5 pin
    // `MinDebris == MaxDebris - 1` (`(0,1)`, `(1,2)`, three at `(2,3)`), which
    // is a coincident span costing no draw, and none is higher — so only a
    // modded rules file inverts it.
    // Phobos' `0x702299` replacement draws the pool over `MinDebris..=MaxDebris`
    // ("Fix the debris count to be in range of Min, Max instead of Min, Max-1");
    // stock keeps native's `MaxDebris - 1` top.
    let mut budget = if data.phobos {
        // Bound actual constructors too. A single oversized entry or an
        // animation-only list would bypass the typed iteration limit.
        debris_budget_phobos(data.min_debris, data.max_debris, host.rng())
            .min(DEBRIS_LOOP_ITERATION_CEILING as i32)
    } else {
        debris_budget(data.min_debris, data.max_debris, host.rng())
    };

    let limit = data.debris_types_limit.unwrap_or_else(|| {
        typed_debris_count(data.debris_types.len(), data.debris_maximums.len()) > 1
    });
    budget = if data.phobos {
        throw_typed_debris_phobos(
            budget,
            data.debris_types,
            data.debris_maximums,
            data.debris_minimums,
            limit,
            owner_house,
            host,
        )?
    } else {
        throw_typed_debris(
            budget,
            data.debris_types,
            data.debris_maximums,
            owner_house,
            host,
        )?
    };

    // `0x702299` gates the metallic arm on `min(DebrisTypes.Count,
    // DebrisMaximums.Count)`, while stock `0x007024D2` tests `DebrisTypes.Count`
    // alone. The two agree unless the type lists names but no maximum.
    let typed_empty = if data.phobos {
        typed_debris_count(data.debris_types.len(), data.debris_maximums.len()) == 0
    } else {
        data.debris_types.is_empty()
    };

    if data.debris_anim_count > 0 {
        throw_shp_debris(
            budget,
            ShpDebrisSource::TypeDebrisAnims,
            data.debris_anim_count,
            host,
        )?;
    } else if typed_empty {
        // No count gate here, unlike the arm above: `0x007024D2` tests only
        // `DebrisTypes.Count` and `0x007024DA` only the budget, then
        // `0x00702525 MOV EAX,[Rules+0x14C] / DEC EAX` feeds the list length
        // straight to `RandomRanged(0, len - 1)` at `0x0070253A`. An empty
        // `[General] MetallicDebris=` therefore still costs `budget` draws in
        // gamemd — the resulting -1 lands in the out-of-bounds index at
        // `0x00702560 MOV EDX,[ECX + EAX*4]`, which is why the caller resolves
        // the name with `.get()` and drops the row rather than inventing one.
        // Native ReadString128 retains15 stock entries, including unread D.
        // Phobos' replacement walks `maxMetallicIndex >= 0` instead, so an
        // empty or wholly unresolved `MetallicDebris=` neither throws nor
        // draws there.
        if data.phobos && data.metallic_debris_count == 0 {
            return Ok(());
        }
        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            data.metallic_debris_count,
            host,
        )?;
    }

    Ok(())
}

/// [`throw_death_debris`] with Phobos 0.4.0.2's hook at `0x00702299`. Each
/// entry draws one raw number and takes at most `MinDebris` pieces: the hook
/// (`0x1001F342` in the clients' Phobos.dll) caps an entry with the field at
/// `+0x5C0`, the smaller bound. A vehicle with only `MaxDebris=` so throws no
/// piece and still spends the draw. `0x007023E5` then goes on as the original.
pub fn throw_older_phobos_death_debris(
    data: &DebrisTypeData<'_>,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<(), NativeX87Error> {
    let mut budget = debris_budget_phobos(data.min_debris, data.max_debris, host.rng())
        .min(DEBRIS_LOOP_ITERATION_CEILING as i32);
    let maximums = if data.debris_types.is_empty() {
        &[]
    } else {
        data.debris_maximums
    };
    for (index, &maximum) in maximums.iter().enumerate() {
        if maximum <= 0 {
            continue;
        }
        let span = maximum.min(data.min_debris).wrapping_add(1);
        let count = (host.rng().next_u32() as i32)
            .wrapping_abs()
            .checked_rem(span)
            .unwrap_or(0)
            .min(budget);
        budget = budget.wrapping_sub(count);
        if let Some(type_id) = data.debris_types.get(index).copied().flatten() {
            for _ in 0..count {
                let origin = host.voxel_origin();
                host.construct_voxel(type_id, owner_house, origin)?;
            }
        }
        if budget <= 0 {
            break;
        }
    }
    if data.debris_anim_count > 0 {
        throw_shp_debris(
            budget,
            ShpDebrisSource::TypeDebrisAnims,
            data.debris_anim_count,
            host,
        )?;
    } else if data.debris_types.is_empty() {
        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            data.metallic_debris_count,
            host,
        )?;
    }
    Ok(())
}

/// Kratos techno-death branch of `0x702299`: the hook calls
/// `PlayExpandDebirs` only when `DebrisTypes.Count > 0`, then returns to
/// `0x7023E5` with `budget = times`, so a type with `DebrisAnims=` still runs
/// that arm and a type without typed entries reaches the stock metallic arm.
fn throw_death_debris_kratos(
    times: i32,
    data: &DebrisTypeData<'_>,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<(), NativeX87Error> {
    if times <= 0 {
        return Ok(());
    }
    if !data.debris_types.is_empty() {
        kratos_play_expand_debris(
            times,
            data.debris_types,
            data.debris_maximums,
            data.metallic_debris_count,
            owner_house,
            host,
        )?;
    }
    if data.debris_anim_count > 0 {
        throw_shp_debris(
            times,
            ShpDebrisSource::TypeDebrisAnims,
            data.debris_anim_count,
            host,
        )?;
    } else if data.debris_types.is_empty() {
        throw_shp_debris(
            times,
            ShpDebrisSource::RulesMetallicDebris,
            data.metallic_debris_count,
            host,
        )?;
    }
    Ok(())
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::rules::voxel_anim_type::VoxelAnimType;
    use crate::sim::rng::SimRng;

    /// A `[VoxelAnims]` section with the stock `[TIRE]` numbers, which is the
    /// only type any stock `DebrisTypes=` line names.
    fn tire() -> VoxelAnimType {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[TIRE]\nElasticity=0.8\nMinAngularVelocity=12.0\nMaxAngularVelocity=24.0\n\
             MinZVel=28.0\nMaxZVel=32.0\nMaxXYVel=10.0\nDuration=150\n",
        );
        VoxelAnimType::from_ini_section("TIRE", ini.section("TIRE").unwrap())
    }

    fn data<'a>(
        max_debris: i32,
        min_debris: i32,
        debris_types: &'a [Option<VoxelAnimTypeId>],
        debris_maximums: &'a [i32],
        debris_anim_count: usize,
        metallic_debris_count: usize,
    ) -> DebrisTypeData<'a> {
        DebrisTypeData {
            max_debris,
            min_debris,
            debris_types,
            debris_maximums,
            debris_minimums: &[],
            debris_types_limit: None,
            phobos: false,
            transported: false,
            debris_anim_count,
            metallic_debris_count,
            kratos: false,
        }
    }

    fn phobos_data<'a>(
        max_debris: i32,
        min_debris: i32,
        debris_types: &'a [Option<VoxelAnimTypeId>],
        debris_maximums: &'a [i32],
        debris_minimums: &'a [i32],
        debris_types_limit: Option<bool>,
    ) -> DebrisTypeData<'a> {
        DebrisTypeData {
            max_debris,
            min_debris,
            debris_types,
            debris_maximums,
            debris_minimums,
            debris_types_limit,
            phobos: true,
            transported: false,
            debris_anim_count: 0,
            metallic_debris_count: 0,
            kratos: false,
        }
    }

    /// One `0x702299`-style typed pass over a numeric host: how many pieces it
    /// constructed and the pool it left for the SHP arms.
    fn phobos_typed(
        budget: i32,
        types: &[Option<VoxelAnimTypeId>],
        maximums: &[i32],
        minimums: &[i32],
        limit: bool,
        rng: &mut SimRng,
    ) -> (usize, i32) {
        let mut host = NumericDebrisHost {
            rng,
            voxel_type: tire(),
            receipt: DeathDebris::default(),
            next_id: 0,
        };
        let left =
            throw_typed_debris_phobos(budget, types, maximums, minimums, limit, None, &mut host)
                .expect("the debris block stays inside the verified x87 domain");
        (host.receipt.voxels.len(), left)
    }

    /// Each live identity contributes to the world hash independently of the
    /// shared constructor cursor. Only this owner may mutate it for the check.
    #[test]
    fn native_identity_changes_world_hash_without_advancing_the_cursor() {
        let mut sim = crate::sim::world::Simulation::new();
        let mut deferred = Vec::new();
        crate::sim::world::emit_debris_voxel(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &sim.map.resolved_terrain,
            &mut sim.alpha_shapes,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::new(1280, 2560, 0),
            true,
            &mut deferred,
            &crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .expect("in domain");
        assert!(deferred.is_empty());
        let id = *sim.voxel_anims().iter().next().unwrap().0;
        let original_id = sim.voxel_anims().get(id).unwrap().native_unique_id();
        let cursor =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref());
        let before = sim.state_hash();
        sim.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .native_unique_id = 99;
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref()),
            cursor
        );
        assert_ne!(sim.state_hash(), before);
        sim.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .native_unique_id = original_id;
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref()),
            cursor
        );
        assert_eq!(sim.state_hash(), before);
    }

    /// Every piece is the stock `[TIRE]` ([`tire`]), whatever its id.
    struct NumericDebrisHost<'a> {
        rng: &'a mut SimRng,
        voxel_type: VoxelAnimType,
        receipt: DeathDebris,
        next_id: u64,
    }

    impl ShpDebrisHost for NumericDebrisHost<'_> {
        fn rng(&mut self) -> &mut SimRng {
            self.rng
        }
        fn construct_anim(
            &mut self,
            source: ShpDebrisSource,
            index: usize,
        ) -> Result<(), NativeX87Error> {
            self.receipt.anims.push(ShpDebrisSpawn { index, source });
            Ok(())
        }
    }

    impl VoxelDebrisHost for NumericDebrisHost<'_> {
        fn voxel_origin(&self) -> IVec3 {
            IVec3::new(1280, 2560, 0)
        }
        fn construct_voxel(
            &mut self,
            type_id: VoxelAnimTypeId,
            owner_house: Option<InternedId>,
            origin: IVec3,
        ) -> Result<(), NativeX87Error> {
            self.next_id += 1;
            // Supplied numeric-fixture identities, not native cursor evidence.
            let object = spawn_debris_piece(
                self.next_id,
                self.next_id as i32,
                type_id,
                &self.voxel_type,
                owner_house,
                origin,
                self.rng,
            )?;
            self.receipt.voxels.push(VoxelDebrisSpawn {
                object,
                attached_system: None,
            });
            Ok(())
        }
    }

    fn throw(input: &DebrisTypeData<'_>, rng: &mut SimRng) -> DeathDebris {
        let mut host = NumericDebrisHost {
            rng,
            voxel_type: tire(),
            receipt: DeathDebris::default(),
            next_id: 0,
        };
        throw_death_debris(input, None, &mut host)
            .expect("the debris block stays inside the verified x87 domain");
        host.receipt
    }

    /// The whole block under Phobos: the pool reaches `MaxDebris`, where the stock
    /// block's `MaxDebris - 1` span tops out one piece lower.
    #[test]
    fn phobos_pool_uses_the_authored_max_debris_through_the_block() {
        let types = [Some(VoxelAnimTypeId(0))];
        let phobos = phobos_data(3, 3, &types, &[10], &[], Some(true));
        let stock = data(3, 2, &types, &[10], 0, 0);
        let mut rng = SimRng::new(9);
        let phobos_pieces = throw(&phobos, &mut rng).voxels.len();
        let mut rng = SimRng::new(9);
        let stock_pieces = throw(&stock, &mut rng).voxels.len();
        assert_eq!(phobos_pieces, 3);
        assert_eq!(stock_pieces, 2, "the stock pool tops out at MaxDebris - 1");
    }

    fn throw_older(input: &DebrisTypeData<'_>, rng: &mut SimRng) -> DeathDebris {
        let mut host = NumericDebrisHost {
            rng,
            voxel_type: tire(),
            receipt: DeathDebris::default(),
            next_id: 0,
        };
        throw_older_phobos_death_debris(input, None, &mut host).unwrap();
        host.receipt
    }

    /// The clients' Phobos caps each entry at `MinDebris`: with only
    /// `MaxDebris=` it draws the pool and one raw number and throws nothing.
    #[test]
    fn older_phobos_caps_each_entry_at_min_debris() {
        let types = [Some(VoxelAnimTypeId(0))];
        for seed in 0..40 {
            let mut rng = SimRng::new(seed);
            let input = phobos_data(3, 0, &types, &[6], &[], None);
            assert!(throw_older(&input, &mut rng).is_empty());
            let mut drawn = SimRng::new(seed);
            debris_budget_phobos(0, 3, &mut drawn);
            drawn.next_u32();
            assert_eq!(rng.logical_view(), drawn.logical_view());

            let mut rng = SimRng::new(seed);
            let input = phobos_data(3, 2, &types, &[6], &[], None);
            let mut drawn = SimRng::new(seed);
            let pool = debris_budget_phobos(2, 3, &mut drawn);
            let count = (drawn.next_u32() as i32).wrapping_abs() % 3;
            let thrown = throw_older(&input, &mut rng).voxels.len();
            assert_eq!(thrown as i32, count.min(pool));
        }
    }

    /// The entries share one pool, and an entry that finds it empty draws
    /// nothing.
    #[test]
    fn older_phobos_stops_at_the_end_of_the_pool() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(0))];
        let input = phobos_data(2, 2, &types, &[6, 6], &[], None);
        for seed in 0..40 {
            let mut drawn = SimRng::new(seed);
            debris_budget_phobos(2, 2, &mut drawn);
            let first = (drawn.next_u32() as i32).wrapping_abs() % 3;
            let mut second = 0;
            let mut rng = SimRng::new(seed);
            let thrown = throw_older(&input, &mut rng).voxels.len();
            if first == 2 {
                // Two pieces, and then no more draws than theirs.
                let one = phobos_data(2, 2, &types[..1], &[6], &[], None);
                let mut alone = SimRng::new(seed);
                assert_eq!(throw_older(&one, &mut alone).voxels.len(), 2);
                assert_eq!(rng.logical_view(), alone.logical_view());
            } else {
                second = thrown as i32 - first;
            }
            assert!((0..=2 - first).contains(&second), "{first} then {second}");
        }
    }

    /// No typed entry: the stock metallic arm; `DebrisAnims=` takes the pool.
    #[test]
    fn older_phobos_keeps_the_original_shp_arms() {
        let mut metallic = phobos_data(3, 3, &[], &[], &[], None);
        metallic.metallic_debris_count = 4;
        assert_eq!(throw_older(&metallic, &mut SimRng::new(1)).anims.len(), 3);
        let types = [Some(VoxelAnimTypeId(0))];
        let mut anims = phobos_data(3, 3, &types, &[0], &[], None);
        anims.debris_anim_count = 2;
        assert_eq!(throw_older(&anims, &mut SimRng::new(1)).anims.len(), 3);
    }

    /// `DebrisTypes.Limit` unset follows `min(DebrisTypes.Count,
    /// DebrisMaximums.Count) > 1`: two entries take one pass, not a restart.
    #[test]
    fn phobos_limit_defaults_to_one_pass_for_a_multi_entry_list() {
        let pair = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let unset = phobos_data(9, 9, &pair, &[2, 2], &[2, 2], None);
        let mut rng = SimRng::new(4);
        let thrown = throw(&unset, &mut rng).voxels.len();
        assert_eq!(thrown, 4, "one pass, then the SHP arms take the rest");
    }

    #[test]
    fn gsi_05_14_no_debris_without_a_positive_maxdebris_and_no_draw_taken() {
        // `TEST ECX,ECX / JLE` at `0x00702291` sits BEFORE the budget draw, so
        // a type with no `MaxDebris=` costs the shared stream nothing.
        let types = [Some(VoxelAnimTypeId(0))];
        let input = data(0, 0, &types, &[3], 6, 20);
        let mut rng = SimRng::new(11);
        assert!(throw(&input, &mut rng).is_empty());
        assert_eq!(rng.logical_view(), SimRng::new(11).logical_view());
    }

    #[test]
    fn gsi_05_14_an_empty_metallic_debris_list_still_spends_the_budget_in_draws() {
        // `0x007024D2` gates the arm on `DebrisTypes.Count` and `0x007024DA` on
        // the budget — there is NO test of `[Rules+0x14C]`. `0x00702525
        // MOV EAX,[EDX+0x14C] / DEC EAX` hands the length straight to
        // `RandomRanged(0, len - 1)` at `0x0070253A`, so an empty list costs
        // `budget` draws in gamemd and lands on an out-of-bounds index the
        // caller resolves away. Skipping the draws instead would shift the
        // shared cursor for every later consumer in the tick.
        let input = data(5, 4, &[], &[], 0, 0);
        let mut rng = SimRng::new(5);
        let thrown = throw(&input, &mut rng);
        assert!(
            thrown.voxels.is_empty(),
            "no DebrisTypes= means no voxel pieces"
        );

        // The budget is exactly 4 (MinDebris == MaxDebris - 1 takes no draw),
        // and each unit spends one RandomRanged draw over the reversed span
        // (0, -1) that native's `DEC EAX` produces on an empty list.
        let mut expected = SimRng::new(5);
        for _ in 0..4 {
            let _ = expected.next_range_i32_inclusive(0, -1);
        }
        assert_eq!(
            rng.logical_view(),
            expected.logical_view(),
            "an empty MetallicDebris list must still spend the budget in draws"
        );
        assert_eq!(thrown.anims.len(), 4);
        assert!(
            thrown
                .anims
                .iter()
                .all(|row| row.source == ShpDebrisSource::RulesMetallicDebris)
        );
    }

    #[test]
    fn gsi_05_14_debris_anims_win_over_the_rules_metallic_list() {
        // `0x007023FC` tests `DebrisAnims.Count` first; only a type with an
        // EMPTY list AND no `DebrisTypes=` falls through to `RulesClass+0x140`
        // at `0x0070252D`. 166 stock sections take the first arm and 158 the
        // second; 13 of the 17 sections spelling `Maxdebris=` would have
        // joined the second arm had the read folded case, which it does not.
        let input = data(9, 7, &[], &[], 6, 20);
        let mut rng = SimRng::new(31);
        let thrown = throw(&input, &mut rng);
        assert!(!thrown.anims.is_empty());
        assert!(
            thrown
                .anims
                .iter()
                .all(|row| row.source == ShpDebrisSource::TypeDebrisAnims && row.index < 6)
        );
    }

    #[test]
    fn gsi_05_14_launch_velocity_pairs_each_draw_with_the_axis_native_pairs() {
        // Draw 3 feeds Y and draw 4 feeds X, both through
        // `|d| % ftol(2 * MaxXYVel) - MaxXYVel`; draw 2 feeds Z through
        // `|d| % ftol(MaxZVel - MinZVel + 1) + MinZVel`. Swapping X and Y (the
        // natural mistake, because native stores Y last) would mirror every
        // piece's scatter across the diagonal.
        let voxel_type = tire();
        let mut rng = SimRng::new(9);
        let mut expected = SimRng::new(9);
        let (d1, d2, d3, d4) = (
            expected.next_u32(),
            expected.next_u32(),
            expected.next_u32(),
            expected.next_u32(),
        );
        let piece = spawn_debris_piece(
            7,
            0,
            VoxelAnimTypeId(0),
            &voxel_type,
            None,
            IVec3::new(0, 0, 0),
            &mut rng,
        )
        .expect("in domain");
        let velocity = piece.bounce.velocity_f32();
        // MaxXYVel = 10.0 -> divisor 20, offset -10. MaxZVel - MinZVel + 1 = 5.
        assert_eq!(velocity[0], ((d4 as i32) % 20).abs() as f32 - 10.0);
        assert_eq!(velocity[1], ((d3 as i32) % 20).abs() as f32 - 10.0);
        assert_eq!(velocity[2], ((d2 as i32) % 5).abs() as f32 + 28.0);
        // MaxAngularVelocity - MinAngularVelocity is 24deg - 12deg = 0.209 rad,
        // so the +1.0 bias leaves a divisor of 1 and the spin is always the
        // MinAngularVelocity end whatever the draw. Reading the keys as degrees
        // would give a divisor of 13 and a spin band that actually varies.
        let _ = d1;
        let at_min = BounceState::init(
            IVec3::new(0, 0, LAUNCH_Z_OFFSET_LEPTONS),
            voxel_type.elasticity,
            DEBRIS_GRAVITY,
            NativeF64Bits::POSITIVE_ZERO,
            piece.bounce.velocity(),
            voxel_type.min_angular_velocity,
            &mut expected,
        )
        .expect("in domain");
        assert_eq!(piece.bounce, at_min);
        assert_eq!(rng.logical_view(), expected.logical_view());
        assert_eq!(piece.duration, 150);
        assert_eq!(piece.stable_id, 7);
    }

    #[test]
    fn gsi_05_14_the_launch_point_is_ten_leptons_above_the_wreck() {
        // `ADD EAX, 0xa` at `0x0074950C` — the constructor lifts the coordinate
        // it got from `ObjectClass::GetCoords` before handing it to
        // `BounceClass::Init`.
        let mut rng = SimRng::new(4);
        let piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::new(1280, 2560, 96),
            &mut rng,
        )
        .expect("in domain");
        // Unlimbo7494E9 retains the unraised Object.Location independently
        // of the Bounce launch height74950C.
        assert_eq!(piece.world_coord(), IVec3::new(1280, 2560, 96));
        assert_eq!(
            piece.bounce().position_leptons(),
            IVec3::new(1280, 2560, 106)
        );
    }

    #[test]
    fn trailers_follow_stock_even_frames_or_the_saved_phobos_countdown() {
        let kind = tire();
        let mut piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &kind,
            None,
            IVec3::ZERO,
            &mut SimRng::new(3),
        )
        .expect("in domain");
        for (frame, expected) in [(11, true), (12, false), (13, false), (14, true)] {
            assert_eq!(piece.begin_ai_visit(), VoxelAnimAiStep::Flight);
            assert_eq!(
                piece.trailer_due(frame, false, kind.duration, 1),
                frame % 2 == 0
            );
            assert_eq!(piece.trailer_due(frame, true, kind.duration, 3), expected);
            assert!(piece.trailer_due(frame, true, kind.duration, 0));
        }
    }

    #[test]
    fn gsi_05_14_a_marked_piece_deletes_before_the_duration_decrement() {
        // `+0x110` is tested at the top of the AI, above the decrement, so a
        // marked object never spends another tick of its duration.
        let mut rng = SimRng::new(3);
        let mut piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::ZERO,
            &mut rng,
        )
        .expect("in domain");
        piece.marked_for_deletion = true;
        assert_eq!(piece.begin_ai_visit(), VoxelAnimAiStep::Delete);
        assert_eq!(piece.duration, 150, "the decrement sits below the gate");
    }

    /// `0x702299`'s replacement with `DebrisTypes.Limit=yes`: one pass, each
    /// entry capped by its own `DebrisMaximums`, and the rest of the pool left
    /// for the SHP arms instead of restarted.
    #[test]
    fn phobos_debris_limit_stops_after_one_pass() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut rng = SimRng::new(7);
        let (thrown, left) = phobos_typed(5, &types, &[1, 1], &[1, 1], true, &mut rng);
        assert_eq!(thrown, 2);
        assert_eq!(left, 3);
    }

    /// The per-entry draw is `RandomRanged(min, max(maximum, 1))`: a floor the
    /// stock selector never reads, a cap that never falls below 1, a floor
    /// above the cap spanning both, and `DebrisMinimums` repeating its last
    /// entry for every index past it.
    #[test]
    fn phobos_debris_draws_each_entry_between_its_floor_and_cap() {
        let types = [Some(VoxelAnimTypeId(0))];
        for seed in 0..8 {
            let mut rng = SimRng::new(seed);
            let (thrown, _) = phobos_typed(20, &types, &[3], &[2], true, &mut rng);
            assert!((2..=3).contains(&thrown), "seed {seed} threw {thrown}");
        }

        // `max(1, DebrisMaximums[i])`: a 0 cap still spans 0..=1, where the
        // stock divisor would pin every entry to 0.
        let mut saw_one = false;
        for seed in 0..8 {
            let mut rng = SimRng::new(seed);
            let (thrown, _) = phobos_typed(3, &types, &[0], &[], true, &mut rng);
            assert!(thrown <= 1, "seed {seed} threw {thrown}");
            saw_one |= thrown == 1;
        }
        assert!(saw_one, "max(1, 0) allows one piece");

        // The floor is not clamped to the cap; `RandomRanged` sorts the pair.
        for seed in 0..8 {
            let mut rng = SimRng::new(seed);
            let (thrown, _) = phobos_typed(6, &types, &[1], &[3], true, &mut rng);
            assert!((1..=3).contains(&thrown), "seed {seed} threw {thrown}");
        }

        // One floor authored for two entries: index 1 repeats it rather than
        // reading 0.
        let pair = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut rng = SimRng::new(2);
        let (thrown, left) = phobos_typed(5, &pair, &[2, 2], &[2], true, &mut rng);
        assert_eq!(thrown, 4, "both entries take the repeated floor");
        assert_eq!(left, 1);
    }

    /// The pool is drawn over `MinDebris..=MaxDebris`, one frame above the
    /// stock top, and the entry that would cross it throws only the remainder.
    #[test]
    fn phobos_debris_pool_reaches_max_debris_and_clamps_the_crossing_entry() {
        let mut rng = SimRng::new(3);
        assert_eq!(debris_budget_phobos(3, 3, &mut rng), 3);
        // Stock draws `MinDebris..=MaxDebris - 1`, so `MinDebris=2,
        // MaxDebris=3` is a coincident span costing no draw.
        assert_eq!(debris_budget(2, 3, &mut rng), 2);

        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        for seed in 0..8 {
            let mut rng = SimRng::new(seed);
            let (thrown, left) = phobos_typed(4, &types, &[3, 3], &[3, 3], true, &mut rng);
            assert_eq!(thrown, 4, "seed {seed}");
            assert_eq!(left, 0, "the spent pool skips the SHP arms");
        }
    }

    /// Phobos `HandleDebrisImpact`'s splash index over whichever resolved list
    /// plays: only `SplashAnims.PickRandom=yes` draws, water takes index 0 and
    /// a meteor the last entry, and an empty list plays nothing.
    #[test]
    fn phobos_splash_index_draws_only_under_pick_random() {
        let mut rng = SimRng::new(5);
        assert_eq!(pick_anim_index(0, false, false, &mut rng), None);
        assert_eq!(pick_anim_index(2, false, false, &mut rng), Some(0));
        assert_eq!(pick_anim_index(3, false, true, &mut rng), Some(2));
        assert_eq!(
            rng.logical_view(),
            SimRng::new(5).logical_view(),
            "neither the water nor the meteor position draws"
        );

        let picks: Vec<usize> = (0..32)
            .map(|_| pick_anim_index(2, true, false, &mut rng).expect("two entries"))
            .collect();
        assert!(
            picks.contains(&0) && picks.contains(&1),
            "PickRandom=yes draws over both entries: {picks:?}"
        );
    }

    /// Phobos' `maxMetallicIndex >= 0` gate: an empty `MetallicDebris=` list
    /// neither throws nor draws, where stock still spends the budget.
    #[test]
    fn phobos_skips_an_empty_metallic_list_without_a_draw() {
        let input = phobos_data(5, 4, &[], &[], &[], None);
        let mut rng = SimRng::new(5);
        assert!(throw(&input, &mut rng).is_empty());
        // Only the pool draw `RandomRanged(4, 5)` remains; the spent pool would
        // otherwise buy four `RulesMetallicDebris` picks over an empty list.
        let mut expected = SimRng::new(5);
        let _ = expected.next_range_i32_inclusive(4, 5);
        assert_eq!(rng.logical_view(), expected.logical_view());
    }

    /// Phobos `0x702299`'s `pThis->Transporter` gate: a techno still inside a
    /// transport reaches nothing, so the block costs no draw.
    #[test]
    fn phobos_skips_a_transported_death_without_a_draw() {
        let types = [Some(VoxelAnimTypeId(0))];
        let mut input = phobos_data(3, 3, &types, &[10], &[], Some(true));
        input.transported = true;
        let mut rng = SimRng::new(9);
        assert!(throw(&input, &mut rng).is_empty());
        assert_eq!(rng.logical_view(), SimRng::new(9).logical_view());
    }

    /// Kratos `0x702299`: `RandomRanged(MinDebris, MaxDebris)` is inclusive;
    /// when the caps sum within the budget every typed piece is created and
    /// the remainder comes from `[General] MetallicDebris=` with the dying
    /// house as owner.
    #[test]
    fn kratos_death_debris_spawns_all_capped_types_then_metallic_remainder() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut input = data(3, 3, &types, &[1, 1], 0, 3);
        input.kratos = true;
        let mut rng = SimRng::new(9);
        let thrown = throw(&input, &mut rng);
        assert_eq!(thrown.voxels.len(), 2);
        assert_eq!(thrown.voxels[0].object.type_id(), VoxelAnimTypeId(0));
        assert_eq!(thrown.voxels[1].object.type_id(), VoxelAnimTypeId(1));
        assert_eq!(thrown.anims.len(), 1);
        assert_eq!(thrown.anims[0].source, ShpDebrisSource::RulesMetallicDebris);
        assert!(thrown.anims[0].index < 3);

        let mut negative = SimRng::new(4);
        assert_eq!(debris_budget_kratos(-3, -1, &mut negative), 0);
        assert_eq!(
            negative.logical_view(),
            SimRng::new(4).logical_view(),
            "MaxDebris <= 0 returns without a draw"
        );
    }

    /// Kratos `PlayExpandDebirs` weighted arm: when `DebrisMaximums` sums
    /// above the budget, each draw picks a type by its cap weight and never
    /// exceeds that type's cap; a capped pick retries instead of spawning.
    #[test]
    fn kratos_death_debris_weighted_selection_respects_each_cap() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut input = data(2, 2, &types, &[1, 3], 0, 4);
        input.kratos = true;
        let mut rng = SimRng::new(5);
        let thrown = throw(&input, &mut rng);
        assert_eq!(thrown.voxels.len(), 2);
        assert!(
            thrown.anims.is_empty(),
            "the weighted arm spends no metallic remainder"
        );
        let first = thrown
            .voxels
            .iter()
            .filter(|piece| piece.object.type_id() == VoxelAnimTypeId(0))
            .count();
        let second = thrown
            .voxels
            .iter()
            .filter(|piece| piece.object.type_id() == VoxelAnimTypeId(1))
            .count();
        assert!(first <= 1, "DebrisMaximums[0] caps the first type");
        assert!(second <= 3, "DebrisMaximums[1] caps the second type");
        assert_eq!(first + second, 2);
    }

    /// Kratos' weighted arm pushes a selected index on its first hit and
    /// spawns one piece before checking `cache.count`, so a zero-cap entry
    /// still produces one piece when first selected.
    #[test]
    fn kratos_weighted_first_hit_spawns_zero_cap_type_once() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut input = data(2, 2, &types, &[0, 5], 0, 4);
        input.kratos = true;
        let mut saw_zero_cap_piece = false;
        for seed in 0..128 {
            let mut rng = SimRng::new(seed);
            let thrown = throw(&input, &mut rng);
            assert_eq!(thrown.voxels.len(), 2, "seed {seed}");
            assert!(thrown.anims.is_empty(), "seed {seed}");
            let zero = thrown
                .voxels
                .iter()
                .filter(|piece| piece.object.type_id() == VoxelAnimTypeId(0))
                .count();
            let five = thrown
                .voxels
                .iter()
                .filter(|piece| piece.object.type_id() == VoxelAnimTypeId(1))
                .count();
            assert!(zero <= 1, "a zero cap spawns at most once: seed {seed}");
            assert_eq!(zero + five, 2, "seed {seed}");
            saw_zero_cap_piece |= zero == 1;
        }
        assert!(
            saw_zero_cap_piece,
            "some seed first-selects the zero-cap entry"
        );
    }

    /// Kratos compares the raw sum of `DebrisMaximums` with `times`: a
    /// negative cap lowers that sum, keeping the capped branch and inflating
    /// the metallic remainder instead of clamping the cap to zero first.
    #[test]
    fn kratos_negative_cap_uses_raw_sum_and_adds_metallic_remainder() {
        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(1))];
        let mut input = data(4, 4, &types, &[-2, 5], 0, 3);
        input.kratos = true;
        let mut rng = SimRng::new(5);
        let thrown = throw(&input, &mut rng);
        assert_eq!(thrown.voxels.len(), 5);
        assert!(
            thrown
                .voxels
                .iter()
                .all(|piece| piece.object.type_id() == VoxelAnimTypeId(1)),
            "the negative-cap type spawns nothing in the capped branch"
        );
        assert_eq!(thrown.anims.len(), 1);
        assert_eq!(thrown.anims[0].source, ShpDebrisSource::RulesMetallicDebris);
    }

    /// Kratos' `0x702299` hook returns 0 when its inclusive draw is zero, so
    /// the original block replays and draws its own `Min..=Max-1` budget with
    /// the shared stream already advanced by the Kratos draw.
    #[test]
    fn kratos_zero_draw_replays_the_stock_budget() {
        let types = [Some(VoxelAnimTypeId(0))];
        let mut input = data(3, 0, &types, &[10], 0, 0);
        input.kratos = true;
        let seed = (0..64)
            .find(|&seed| {
                let mut rng = SimRng::new(seed);
                debris_budget_kratos(0, 3, &mut rng) == 0
            })
            .expect("a seed draws zero from 0..=3");
        let mut rng = SimRng::new(seed);
        let mut expected = rng.clone();
        assert_eq!(debris_budget_kratos(0, 3, &mut expected), 0);
        let stock_budget = debris_budget(0, 3, &mut expected);
        let thrown = throw(&input, &mut rng);
        assert_eq!(
            thrown.voxels.len(),
            usize::try_from(stock_budget).unwrap(),
            "the stock block replays after the zero Kratos draw"
        );
    }
}
