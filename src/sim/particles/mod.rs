//! Particle systems — authoritative sim state for visual + damage particle effects.
//!
//! Two-tier model:
//!   - `ParticleSystem` — container that owns a `Vec<Particle>`, manages spawning,
//!     dispatches per-tick AI based on its `ParticleSystemBehavesLike` type.
//!   - `Particle` — individual entity with position, velocity, lifetime, animation
//!     state, optionally dealing damage to cell occupants (gas / fire variants).
//!
//! Systems live in the shared object substrate and enter its `LogicVector`.
//! Particles never enter global storage or the active-object vector: they are
//! owned by their parent system. In a match, a system no object holds whose
//! type changes nothing but its picture is a presentation system instead
//! (`PresentedSystems`), which only the presentation runs and draws.
//!
//! Smoke / Gas / Fire use the existing SHP render pipeline. Spark and Railgun
//! enter the shared live-object dispatch and draw as coloured points.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ and util/ only.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType, ParticleTypeId};
use crate::sim::intern::InternedId;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::spawn::next_particle_identity;
use crate::sim::particles::spawn::presentation_order_of;
use crate::sim::rng::SimRng;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::particle_rng;
use crate::sim::world::unlimbo_particle_alpha_shape;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::collections::BTreeMap;

pub mod ares_system;
pub mod fire;
pub mod gas;
mod links;
pub mod railgun;
pub mod smoke;
pub mod spark;
pub mod spark_spawn;
pub mod spark_world;
pub mod spawn;
pub mod system_ai;
pub mod web;
pub mod wind;

#[cfg(all(test, tests_sim_p_s))]
mod ares_gas_tests;
#[cfg(all(test, tests_sim_p_s))]
mod fire_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod gas_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod native_fixture;
#[cfg(all(test, tests_sim_p_s))]
mod native_identity_tests;
#[cfg(all(test, tests_sim_p_s))]
mod phobos_particle_tests;
// Ares simulates this Railgun system itself (hooks 0x62DF05, 0x62FD60).
#[cfg(all(test, tests_sim_p_s))]
mod railgun_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod virus_tests;

/// The first id of a presentation particle system or particle
/// ([`ParticleSystemStore`]'s `presented`). Shared ids count up from 1
/// ([`crate::sim::world::ObjectSubstrate::allocate_stable_id`]) and never
/// reach it, and the local anims' ids start above its range
/// (`anim_class::is_local_anim_id`).
const PRESENTED_ID_BASE: u64 = 1 << 55;

/// Whether `id` names a presentation particle system or particle, one only
/// the presentation runs and draws ([`Simulation::spawn_effect_particle_system`]).
pub fn is_presented_particle_id(id: u64) -> bool {
    (PRESENTED_ID_BASE..1 << 56).contains(&id)
}

/// The seed of the presentation particles' stream. Their draws are no other
/// game's business, so any seed serves; a fixed one draws the same smoke on
/// every run.
const PRESENTED_RNG_SEED: u64 = 0x5EED;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleSystem {
    stable_id: u64,
    /// AbstractClass+10, independent of the Rust handle. Original630100 calls
    /// Object5F6250 -> Abstract410410 to checksum it;630090 ->410320 saves it.
    native_unique_id: i32,
    type_id: ParticleSystemTypeId,
    #[serde(with = "ivec3_serde")]
    coords: IVec3,
    /// Constructor62DE6D: Location minus owner GetCoords, in world leptons.
    /// Smoke AI adds this unchanged displacement to moving owners' GetCoords.
    #[serde(with = "ivec3_serde")]
    offset: IVec3,
    particles: Vec<Particle>,
    // Native +E8, owned by ParticleSystem: repeatedly stored binary32.
    spawn_timer: NativeF32Bits,
    lifetime: i32,
    spark_spawn_frames: i32,
    facing: u8,
    /// Constructor62DE35..62DE5A: the owner's TarCom when it is a Techno,
    /// otherwise the supplied target only when no owner was supplied.
    target_ref: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    /// Phobos `AnimExt::AttachedSystem`: the owning Anim id when the native
    /// owner pointer is an `AnimClass` instead of a Techno/VoxelAnim.
    #[serde(default)]
    owner_anim: Option<u64>,
    #[serde(with = "ivec3_serde")]
    target_coords: IVec3,
    /// `+0xFC`. gamemd's Load (`0x0062FF20`) swizzles the type, target, owner
    /// and particle pointers but not this one, so after a load it keeps a
    /// stale House pointer that gas damage credits (`0x0062C2CC`). VERA
    /// restores the House by name instead; kept.
    owner_house: Option<InternedId>,
    /// `ParticleSystemClass+0xF8` — one byte with two jobs, and this engine
    /// used to model it as two fields that drifted apart.
    ///
    /// gamemd-derived: `ParticleSystemClass::AI @ 0x0062FD60` decrements the
    /// lifetime at `+0xEC` and calls vtable `+0xF8` when it reaches exactly
    /// zero; that entry (`0x006301E0`) does nothing but `*(byte*)(this+0xF8) =
    /// 1`. `AI_Smoke @ 0x0062ED40` sets the same byte at `0x0062F218` when its
    /// spawn accumulator passes `SpawnCutoff`, and reads it at `0x0062F047` to
    /// skip spawning; `AI_Spark @ 0x0062E840` sets it at `0x0062EC73` when the
    /// spark countdown runs out. Removal is then
    /// `alive && this[+0xF8] && particle_count == 0`.
    ///
    /// So "finished spawning" and "marked for removal" are not two states in
    /// native — they are one. Splitting them here let a system with
    /// `Lifetime=-1` (which every stock Spark system has, since none authors
    /// `Lifetime=`) finish spawning, empty out, and then never retire.
    done_spawning: bool,
    /// FireAt stored this system in its owner's `+0x304` (`0x006FF1A7`). The
    /// owner's releases clear that slot; [`Self::apply_fire_link_release`]
    /// gives the system the done byte their vt+0xF8 call sets.
    #[serde(default)]
    owner_fire_link: bool,
    alive: bool,
    in_limbo: bool,
    /// Ares 3.0 ParticleSystemExt (`ares_system`): present for a system Ares
    /// simulates itself, from the constructor hook `0x62DF05` on.
    #[serde(default)]
    ares: Option<Box<ares_system::AresParticleSystemExt>>,
    /// VERA-only: a presentation system's place in submission order when it
    /// was made (`DisplayLayers::unshared_order`), where the picture draws it
    /// among Ground's members (`Simulation::picture_draw_order`). Zero for a
    /// shared system, which Display holds.
    #[serde(skip)]
    presentation_order: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Particle {
    /// Shared Object handle for its native Display AIR entry.
    stable_id: u64,
    /// Original630100 reads each owned Particle's GetUniqueID for its CRC;
    /// ParticleSave62D810 -> AbstractSave410320 also retains this signed word.
    native_unique_id: i32,
    type_id: ParticleTypeId,
    #[serde(with = "ivec3_serde")]
    coords: IVec3,
    #[serde(with = "ivec3_serde")]
    origin: IVec3,
    /// Constructor62B674..62B69F retains both endpoints; GetDrawFrame62D830
    /// uses them even after the parent system has retired.
    #[serde(with = "ivec3_serde")]
    target: IVec3,
    /// Constructor62B707..62B71B stores the original (unclamped) source as
    /// floats for every particle. AI_Railgun62C3A0 advances these words.
    float_position: [NativeF32Bits; 3],
    /// Shared +B0/+B4/+B8 colour state, initialized by Constructor62B5E0
    /// for every behavior and consumed by Spark/Railgun AI and drawing.
    start_rgb: [u8; 3],
    color_index: i32,
    color_accumulator: NativeF64Bits,
    /// `+0x10C`: the constructor's normalized target vector, which Fire's AI
    /// scales into its step and AI_Railgun replaces with its drift vector.
    /// It is distinct from the Gas motion words.
    direction: [NativeF32Bits; 3],
    /// Particle+CC/D0/D4. Constructor62B634 initializes (0,0,-1); Gas AI
    /// replaces these words before Move62D2A0 consumes them.
    motion: [NativeF32Bits; 3],
    // Native +E4. All class bodies mutate this one stored scalar.
    velocity: NativeF32Bits,
    lifetime_remaining: i16,
    damage_counter: i16,
    state_ai_advance: u8,
    animation_state: u8,
    translucency: u8,
    marked_for_deletion: bool,

    drift_x: i32,
    drift_y: i32,
    drift_z: i32,

    /// `+0x100`: Fire's step, written by its AI (`0x0062CBB0`) and added to
    /// Location by its move (`0x0062D64E`). Zero for every other behavior.
    prev_delta: [i32; 3],
    /// VERA-only: a presentation particle's place in submission order when
    /// it was made, where the picture draws it among Air's members
    /// (`Simulation::picture_draw_order`). Zero for a shared particle.
    #[serde(skip)]
    presentation_order: u64,
}

impl Particle {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stable_id_for_test(&mut self, value: u64) {
        self.stable_id = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_damage_counter_for_test(&mut self, value: i16) {
        self.damage_counter = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_ai_advance_for_test(&mut self, value: u8) {
        self.state_ai_advance = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_x_for_test(&mut self, value: i32) {
        self.drift_x = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_y_for_test(&mut self, value: i32) {
        self.drift_y = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_z_for_test(&mut self, value: i32) {
        self.drift_z = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn direction_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.direction
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn motion_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.motion
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn prev_delta_mut_for_test(&mut self) -> &mut [i32; 3] {
        &mut self.prev_delta
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lifetime_remaining_for_test(&mut self, value: i16) {
        self.lifetime_remaining = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_origin_for_test(&mut self, value: IVec3) {
        self.origin = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_color_for_test(&mut self, rgb: [u8; 3], index: i32, accumulator: NativeF64Bits) {
        self.start_rgb = rgb;
        self.color_index = index;
        self.color_accumulator = accumulator;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn float_position_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.float_position
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_for_test(&mut self, target: IVec3) {
        self.target = target;
    }

    pub const fn type_id(&self) -> ParticleTypeId {
        self.type_id
    }

    pub const fn coords(&self) -> IVec3 {
        self.coords
    }

    pub const fn origin(&self) -> IVec3 {
        self.origin
    }

    pub const fn direction(&self) -> [NativeF32Bits; 3] {
        self.direction
    }

    pub const fn motion(&self) -> [NativeF32Bits; 3] {
        self.motion
    }

    pub const fn lifetime_remaining(&self) -> i16 {
        self.lifetime_remaining
    }

    pub const fn damage_counter(&self) -> i16 {
        self.damage_counter
    }

    pub const fn state_ai_advance(&self) -> u8 {
        self.state_ai_advance
    }

    pub const fn animation_state(&self) -> u8 {
        self.animation_state
    }

    pub const fn translucency(&self) -> u8 {
        self.translucency
    }

    pub const fn marked_for_deletion(&self) -> bool {
        self.marked_for_deletion
    }

    pub const fn drift_x(&self) -> i32 {
        self.drift_x
    }

    pub const fn drift_y(&self) -> i32 {
        self.drift_y
    }

    pub const fn drift_z(&self) -> i32 {
        self.drift_z
    }

    pub const fn target(&self) -> IVec3 {
        self.target
    }
    pub const fn float_position(&self) -> [NativeF32Bits; 3] {
        self.float_position
    }
    pub const fn start_rgb(&self) -> [u8; 3] {
        self.start_rgb
    }
    pub const fn color_index(&self) -> i32 {
        self.color_index
    }
    pub const fn color_accumulator(&self) -> NativeF64Bits {
        self.color_accumulator
    }

    /// ParticleClass::GetDrawFrame @ 0x0062D830: Fire projects each saved
    /// endpoint separately through6D2140, then75F230. Both animation bytes
    /// are sign-extended; unknown behavior returns frame zero.
    pub fn draw_frame(&self, kind: &ParticleType) -> i32 {
        let state = i32::from(self.animation_state as i8);
        match kind.behaves_like {
            // Firestorm 2.0 `ParticleClass::Get_Image_Data` 0x005A4D80 (its
            // table at 0x005A4E60) gives a Web particle its state too.
            ParticleBehavesLike::Gas | ParticleBehavesLike::Smoke | ParticleBehavesLike::Web => {
                state
            }
            ParticleBehavesLike::Fire => {
                let project = |point: IVec3| {
                    let (x, y) = crate::util::lepton::project_absolute_lepton_xy(point.x, point.y);
                    (
                        x,
                        y.wrapping_sub(crate::util::native_x87::adjust_for_z_standard(point.z)),
                    )
                };
                let octant = crate::util::direction::direction_from_projected(
                    project(self.origin),
                    project(self.target),
                );
                state + (octant & 3) * i32::from(kind.end_state_ai as i8)
            }
            ParticleBehavesLike::Unknown
            | ParticleBehavesLike::Spark
            | ParticleBehavesLike::Railgun => 0,
        }
    }

    pub const fn prev_delta(&self) -> [i32; 3] {
        self.prev_delta
    }

    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    /// A presentation particle's place in submission order (`presentation_order`).
    pub const fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_velocity_for_test(&mut self, velocity: NativeF32Bits) {
        self.velocity = velocity;
    }

    pub fn velocity(&self) -> NativeF32Bits {
        self.velocity
    }

    pub fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    /// Constructor state shared by every particle spawn: the type's velocity,
    /// damage counter, state-AI advance, start state and translucency, with
    /// normalized direction and drift. Original Particle62B5E0 reaches
    /// Abstract410230 -> Scenario68BCB0 before its lifetime draw. Spark, Fire,
    /// Smoke and Gas all use this boundary; children never join global Logic.
    /// Executed constructor/CRC controls: tools/procedural_drawing_oracle/electric_bolt.
    pub(super) fn new(
        type_id: ParticleTypeId,
        coords: IVec3,
        target: IVec3,
        rules: &crate::rules::ruleset::RuleSet,
        substrate: &mut ObjectSubstrate,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        alpha_shapes: &mut AlphaShapes,
    ) -> Self {
        let pt = rules.particle_type(type_id);
        let particle = Self::new_with_ground(
            type_id,
            coords,
            target,
            pt,
            substrate,
            rng,
            native_unique_ids_slot,
            resolved_terrain,
            |terrain, x, y| spark_world::constructor_ground_height(terrain, x, y),
        )
        .expect("particle construction requires supported ground facts");
        Simulation::reveal_particle(&mut *substrate, particle.stable_id);
        unlimbo_particle_alpha_shape(&mut *alpha_shapes, &particle, rules);
        particle
    }

    /// Constructor62B5E0 terrain seam used by the existing Spark controls,
    /// including the colour seed (`0x0062BA51`) for any type with a
    /// `ColorList`. Spark registers only after that colour initialization.
    pub(super) fn new_with_ground<E, F>(
        type_id: ParticleTypeId,
        coords: IVec3,
        target: IVec3,
        pt: &ParticleType,
        substrate: &mut ObjectSubstrate,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        mut ground: F,
    ) -> Result<Self, E>
    where
        F: FnMut(
            Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
            i32,
            i32,
        ) -> Result<Option<i32>, E>,
    {
        let (native_unique_id, stable_id) =
            next_particle_identity(&mut *substrate, &mut *native_unique_ids_slot);
        let divisor = if pt.behaves_like == ParticleBehavesLike::Railgun {
            10
        } else {
            pt.max_ec as u32
        };
        // Particle62B7DE..62B811: Smoke alone takes this signed-remainder
        // raw draw before the shared lifetime draw (issue1413).
        let velocity = if pt.behaves_like == ParticleBehavesLike::Smoke {
            let delta =
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_raw_modulo_signed(2);
            crate::util::native_x87::MaskedX87Chop53::store_f32_masked_chop(
                crate::util::native_x87::MaskedX87Chop53::add(
                    crate::util::native_x87::MaskedX87Chop53::load_f32(pt.velocity),
                    crate::util::native_x87::MaskedX87Chop53::load_i32(delta),
                ),
            )
        } else {
            pt.velocity
        };
        // The native Particle constructor (0x0062B5E0) divides its lifetime
        // draw by MaxEC, so `MaxEC=0`, which only a map or mod can set, traps
        // in gamemd. VERA carries on: no draw and no extra lifetime. The
        // identity and any Smoke draw are already taken here and the callers
        // cannot carry a refusal, so the particle is still built.
        let lifetime_extra = if divisor == 0 {
            log::warn!("particle type {type_id:?} has MaxEC=0: no lifetime draw");
            0
        } else {
            particle_rng(&mut substrate.particle_systems, &mut *rng).next_raw_abs_modulo(divisor)
                as i16
        };
        let lifetime_remaining = (pt.max_ec as i16).wrapping_add(lifetime_extra);
        let location = floor_constructor_coords_with(coords, |x, y| ground(terrain, x, y))?;
        let direction = spawn::native_velocity(coords, target);
        let advance = spawn::spawn_state_ai_advance(pt, coords, target, direction, velocity);
        let start_rgb =
            spark_spawn::constructor_start_color(&mut substrate.particle_systems, &mut *rng, pt)
                .expect("a ranged draw scales to a finite colour fraction");
        let particle = Particle {
            stable_id,
            native_unique_id,
            type_id,
            coords: location,
            origin: coords,
            target,
            float_position: coords.to_array().map(|axis| {
                use crate::util::native_x87::MaskedX87Chop53 as Fpu;
                Fpu::store_f32_masked_chop(Fpu::load_i32(axis))
            }),
            start_rgb,
            color_index: 0,
            color_accumulator: NativeF64Bits::POSITIVE_ZERO,
            direction,
            motion: [
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::from_bits(0xbf80_0000),
            ],
            velocity,
            lifetime_remaining,
            damage_counter: pt.max_dc as i16,
            state_ai_advance: advance,
            animation_state: pt.start_state_ai,
            translucency: pt.translucency,
            marked_for_deletion: false,
            drift_x: 0,
            drift_y: 0,
            drift_z: 0,
            prev_delta: [0; 3],
            presentation_order: presentation_order_of(&substrate.display, stable_id),
        };
        Ok(particle)
    }
}

impl ParticleSystem {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_coords_for_test(&mut self, value: IVec3) {
        self.coords = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_done_spawning_for_test(&mut self, value: bool) {
        self.done_spawning = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_facing_for_test(&mut self, value: u8) {
        self.facing = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lifetime_for_test(&mut self, value: i32) {
        self.lifetime = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_offset_for_test(&mut self, value: IVec3) {
        self.offset = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_entity_for_test(&mut self, value: Option<u64>) {
        self.owner_entity = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_house_for_test(&mut self, value: Option<InternedId>) {
        self.owner_house = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_particles_for_test(&mut self, value: Vec<Particle>) {
        self.particles = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spark_spawn_frames_for_test(&mut self, value: i32) {
        self.spark_spawn_frames = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stable_id_for_test(&mut self, value: u64) {
        self.stable_id = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_coords_for_test(&mut self, value: IVec3) {
        self.target_coords = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_ref_for_test(&mut self, value: Option<crate::sim::combat::TargetKind>) {
        self.target_ref = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn particles_mut_for_test(&mut self) -> &mut Vec<Particle> {
        &mut self.particles
    }

    /// `0x006301F0`, which the refinery smoke calls right after each
    /// constructor (`0x004599CD`): the system lives `lifetime` frames.
    pub(crate) fn override_lifetime(&mut self, lifetime: i32) {
        self.lifetime = lifetime;
    }

    /// BuildingClass::ReceiveDamage's NowYellow arm for its natural system
    /// (`0x004426B6..0x004426C2`): FLD the spawn timer (`+0xE8`), FMUL the
    /// binary32 1.5 at `0x007E4460`, FSTP it back.
    pub(crate) fn slow_spawning_at_yellow(&mut self) {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        const ONE_AND_A_HALF: NativeF32Bits = NativeF32Bits::from_bits(0x3FC0_0000);
        self.spawn_timer = X87::store_f32_masked_chop(X87::mul(
            X87::load_f32(self.spawn_timer),
            X87::load_f32(ONE_AND_A_HALF),
        ));
    }

    pub const fn stable_id(&self) -> u64 {
        self.stable_id
    }

    /// A presentation system's place in submission order (`presentation_order`).
    pub const fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    pub const fn type_id(&self) -> ParticleSystemTypeId {
        self.type_id
    }

    pub const fn coords(&self) -> IVec3 {
        self.coords
    }

    pub const fn offset(&self) -> IVec3 {
        self.offset
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    /// The Ares records of a system Ares simulates ([`ares_system`]).
    pub fn ares(&self) -> Option<&ares_system::AresParticleSystemExt> {
        self.ares.as_deref()
    }

    /// No ParticleClass child (`+0xCC`) and, under Ares 3.0
    /// (`ExtData::Update @ 10026C70`), no record of its own either: the
    /// emptiness the AI tail retires a done system on.
    pub(crate) fn holds_no_particles(&self) -> bool {
        if self.ares.as_ref().is_some_and(|ext| !ext.is_empty()) {
            return false;
        }
        self.particles.is_empty()
    }

    pub const fn lifetime(&self) -> i32 {
        self.lifetime
    }

    pub const fn spark_spawn_frames(&self) -> i32 {
        self.spark_spawn_frames
    }

    pub const fn facing(&self) -> u8 {
        self.facing
    }

    pub const fn target_ref(&self) -> Option<crate::sim::combat::TargetKind> {
        self.target_ref
    }

    pub const fn owner_entity(&self) -> Option<u64> {
        self.owner_entity
    }

    pub const fn owner_anim(&self) -> Option<u64> {
        self.owner_anim
    }

    /// Phobos `AnimExt::AttachedSystem` coordinate follow for an animation
    /// owner: the owning Anim's current world coordinate plus the constructor
    /// displacement. All particle-system behaviors use the same follow so an
    /// attached non-Smoke system is not left behind as the animation moves.
    pub(crate) fn owner_anim_follow_coords(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
        anims: &crate::sim::anim_class::AnimStore,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Option<IVec3> {
        let anim_id = self.owner_anim?;
        let origin =
            crate::sim::anim_class::anim_absolute_coord(entities, anims, terrain, anim_id)?;
        Some(IVec3::new(
            origin.x.wrapping_add(self.offset.x),
            origin.y.wrapping_add(self.offset.y),
            origin.z.wrapping_add(self.offset.z),
        ))
    }

    /// Phobos `AnimExt::DeleteAttachedSystem`: clear the animation owner and
    /// stop further emission before the scheduled deletion.
    pub(crate) fn detach_anim_owner(&mut self) {
        if self.owner_anim.take().is_some() {
            self.done_spawning = true;
        }
    }

    pub const fn target_coords(&self) -> IVec3 {
        self.target_coords
    }

    pub const fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    pub const fn done_spawning(&self) -> bool {
        self.done_spawning
    }

    fn advance_lifetime(&mut self) {
        self.lifetime = self.lifetime.wrapping_sub(1);
        if self.lifetime == 0 {
            self.mark_done_spawning();
        }
    }

    /// ParticleSystem virtual F8 ->6301E0: set the native completion byte.
    /// Subtype AI controls emission; SystemAI62FD60 owns done-and-empty
    /// retirement. Existing children, Alive and expiry broadcasts stay intact.
    pub(crate) fn mark_done_spawning(&mut self) {
        self.done_spawning = true;
    }

    pub const fn owner_fire_link(&self) -> bool {
        self.owner_fire_link
    }

    /// The owner's release of `+0x304` (Foot `0x004D954B`, Assign_Target
    /// `0x006FCF78`, ReceiveDamage `0x00702220`) calls this system's vt+0xF8,
    /// which only sets the done byte (`0x006301E0`), and clears the slot. Only
    /// this system's AI reads that byte, whatever its behavior, so the system
    /// sets it here, before each of those reads, once its owner no longer
    /// holds it. An owner gone altogether also ends spawning: AI_Fire's owner
    /// test sets the byte too.
    pub(crate) fn apply_fire_link_release(
        &mut self,
        entities: &crate::sim::entity_store::EntityStore,
    ) {
        if !self.owner_fire_link {
            return;
        }
        let held = self
            .owner_entity
            .and_then(|owner| entities.get(owner))
            .is_some_and(|owner| {
                owner.seldom.fire_particle_system.system() == Some(self.stable_id)
            });
        if !held {
            self.owner_fire_link = false;
            self.done_spawning = true;
        }
    }

    /// The objects [`ParticleSystemStore::pointer_expired`] compares outside
    /// the child vector: the target (`+0xE4`), owner (`+0xE0`) and the Phobos
    /// owning Anim when the native owner pointer is an `AnimClass`.
    fn named_objects(&self) -> [Option<u64>; 3] {
        [
            match self.target_ref {
                Some(crate::sim::combat::TargetKind::Entity(id)) => Some(id),
                _ => None,
            },
            self.owner_entity,
            self.owner_anim,
        ]
    }

    /// Independent check for a broadcast. Include the child bodies so a
    /// detached particle accidentally left in the system is detected.
    pub(crate) fn expiry_names(&self) -> impl Iterator<Item = Option<u64>> + '_ {
        self.named_objects().into_iter().chain(
            self.particles
                .iter()
                .map(|particle| Some(particle.stable_id())),
        )
    }

    /// SystemPointerExpired62FEA4..62FEE2 stable-removes the matching
    /// child reference. Rust transfers the uniquely owned body to the
    /// retained store rather than freeing it with that vector element.
    /// Source/control: procedural_drawing_oracle/welding live cleanup.
    pub(crate) fn remove_expired_child(&mut self, expired: u64) -> Option<Particle> {
        let index = self
            .particles
            .iter()
            .position(|particle| particle.stable_id() == expired)?;
        Some(self.particles.remove(index))
    }

    pub fn alive(&self) -> bool {
        self.alive
    }
    pub fn in_limbo(&self) -> bool {
        self.in_limbo
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_spawn_timer_for_test(&mut self, value: NativeF32Bits) {
        self.spawn_timer = value;
    }

    pub fn spawn_timer(&self) -> NativeF32Bits {
        self.spawn_timer
    }

    pub fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    /// Declared synthetic state for tests that exercise storage or AI directly.
    /// Runtime construction always goes through `Simulation::spawn_particle_system`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_fixture(
        stable_id: u64,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
    ) -> Self {
        Self {
            stable_id,
            native_unique_id: 0,
            type_id,
            coords,
            offset: IVec3::ZERO,
            particles: Vec::new(),
            spawn_timer: NativeF32Bits::ONE,
            lifetime: -1,
            spark_spawn_frames: 0,
            facing: 0x1D,
            target_ref: None,
            owner_entity: None,
            owner_anim: None,
            target_coords: IVec3::ZERO,
            owner_house: None,
            done_spawning: false,
            owner_fire_link: false,
            alive: true,
            in_limbo: false,
            ares: None,
            presentation_order: 0,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Particle {
    /// Synthetic particle state without allocating a runtime identity or RNG draw.
    pub(crate) fn test_fixture(type_id: ParticleTypeId, coords: IVec3) -> Self {
        Self {
            stable_id: 0,
            native_unique_id: 0,
            type_id,
            coords,
            origin: coords,
            target: coords,
            float_position: coords.to_array().map(|axis| {
                use crate::util::native_x87::MaskedX87Chop53 as Fpu;
                Fpu::store_f32_masked_chop(Fpu::load_i32(axis))
            }),
            start_rgb: [0; 3],
            color_index: 0,
            color_accumulator: NativeF64Bits::POSITIVE_ZERO,
            direction: [NativeF32Bits::POSITIVE_ZERO; 3],
            motion: [NativeF32Bits::POSITIVE_ZERO; 3],
            velocity: NativeF32Bits::POSITIVE_ZERO,
            lifetime_remaining: 0,
            damage_counter: 0,
            state_ai_advance: 0,
            animation_state: 0,
            translucency: 0,
            marked_for_deletion: false,
            drift_x: 0,
            drift_y: 0,
            drift_z: 0,
            prev_delta: [0; 3],
            presentation_order: 0,
        }
    }
}

// ParticleCtor62B8B1/62B8C2: repeat the lookup only on the floor arm.
// Missing-terrain None is the existing fixture policy; retail always has a map.
pub(super) fn floor_constructor_coords_with<E, F>(
    system_coords: IVec3,
    mut ground_height: F,
) -> Result<IVec3, E>
where
    F: FnMut(i32, i32) -> Result<Option<i32>, E>,
{
    let first_ground = ground_height(system_coords.x, system_coords.y)?;
    let z = if first_ground.is_some_and(|ground| system_coords.z <= ground) {
        ground_height(system_coords.x, system_coords.y)?.unwrap_or(system_coords.z)
    } else {
        system_coords.z
    };
    Ok(IVec3::new(system_coords.x, system_coords.y, z))
}

mod ivec3_serde {
    use glam::IVec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S>(value: &IVec3, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        [value.x, value.y, value.z].serialize(serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<IVec3, D::Error>
    where
        D: Deserializer<'de>,
    {
        let [x, y, z] = <[i32; 3]>::deserialize(deserializer)?;
        Ok(IVec3::new(x, y, z))
    }
}

/// Deterministic store for `ParticleSystem` instances.
///
/// BTreeMap-backed so storage iteration is deterministic.
/// A shared system's identity is assigned by `ObjectSubstrate`; only the
/// presentation systems ([`PresentedSystems`]) take ids from a counter here.
/// Shared systems publish their external links before expiry callbacks.
/// Particle bodies stay private to their system until detached.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParticleSystemStore {
    systems: BTreeMap<u64, ParticleSystem>,
    /// Scenario setup's DAT_A8ED78. The system/children remain in the one
    /// ordinary store; this is its saved singleton reference, not another body.
    gas_cloud_system: Option<u64>,
    /// Exclusive ownership after SystemPointerExpired removes a child
    /// reference. Reference removal alone preserves Object+90 and Display;
    /// ordinary UnInit then conceals it, clears Alive and queues destruction.
    /// The shared DeferredDeleteQueue owns ordering until the725C70 drain.
    detached_particles: BTreeMap<u64, DetachedParticle>,
    #[serde(skip)]
    links: links::SystemLinks,
    /// Reused child ids for callbacks that can change the live list.
    #[serde(skip)]
    walk_scratch: Vec<u64>,
    /// The presentation systems ([`PresentedSystems`]). The by-id reads and
    /// writes find them; the readers of the shared systems ([`Self::iter`],
    /// [`Self::len`], [`Self::display_particles`]), the touch log, saves and
    /// the world hash leave them out. A clone takes them along, so the
    /// presentation copy draws them.
    #[serde(skip)]
    presented: PresentedSystems,
}

/// VERA-only: the particle systems that change nothing but their own picture
/// and that no simulation object holds, made and run as presentation objects
/// ([`Simulation::spawn_effect_particle_system`]). They and their particles
/// take ids from their own range ([`is_presented_particle_id`]), unique ids
/// and draws from their own counter and stream, and no Logic, Display or
/// pending-delete slot; no expiry names them and none of theirs is announced,
/// but they hear the expiry of an object they name
/// ([`ParticleSystemStore::presented_pointer_expired`]). Nothing in the
/// simulation reads them, so they may differ between games.
#[derive(Debug, Clone)]
struct PresentedSystems {
    systems: vera20k_sim_storage::sim::dense_id_map::DenseIdMap<ParticleSystem>,
    /// The id the next presentation system or particle takes.
    next_id: u64,
    /// The unique id (AbstractClass+10) the next one takes: a particle's
    /// state-AI cadence reads its parity (`system_ai::state_advance_due`).
    next_unique_id: i32,
    /// The stream their draws take in place of Scenario's
    /// ([`ParticleSystemStore::system_and_rng_mut`]).
    rng: SimRng,
    /// The damage smoke each owner has, by owner: the presentation's side of
    /// `TechnoClass+0x310` (`crate::sim::particles::spawn::maintain_damage_smoke_after_receive`).
    /// Like that slot, which the smoke's own Limbo clears, it names the smoke
    /// until the smoke ends, also after the smoke has let go of its owner.
    damage_smoke: LookupMap<u64, u64>,
    /// Each damage smoke's owner, by smoke, so the smoke's end clears
    /// [`Self::damage_smoke`].
    damage_smoke_owners: LookupMap<u64, u64>,
    /// Systems indexed by each object id they name as target or owner, so
    /// pointer expiry finds affected presentation systems in O(1).
    names: LookupMap<u64, SmallVec<[u64; 2]>>,
    /// Set while presentation particles are made or run
    /// ([`crate::sim::particles::spawn::begin_presenting_particles`]).
    running: bool,
    /// Deferred visits in ascending system id order.
    walk: Vec<smoke::PresentedVisit>,
}

impl Default for PresentedSystems {
    fn default() -> Self {
        Self {
            systems: Default::default(),
            next_id: PRESENTED_ID_BASE,
            next_unique_id: 1,
            rng: SimRng::new(PRESENTED_RNG_SEED),
            damage_smoke: LookupMap::default(),
            damage_smoke_owners: LookupMap::default(),
            names: LookupMap::default(),
            running: false,
            walk: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DetachedParticle {
    body: Particle,
    object_alive: bool,
    /// Object+81 is independent of Alive: common Limbo can precede UnInit.
    in_limbo: bool,
}

impl DetachedParticle {
    /// Whether the body still draws: alive and out of Limbo.
    fn draws(&self) -> bool {
        self.object_alive && !self.in_limbo
    }
}

/// Where a Display particle ([`ParticleSystemStore::display_particles`]) is
/// kept, so a reader can find it again without walking every system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayParticlePlace {
    /// Entry `index` of system `system`'s particles.
    InSystem { system: u64, index: usize },
    /// A body detached from its system, kept under its own id.
    Detached,
}

/// Live particle and system counts across shared, detached, presentation and
/// Ares particle storage. Derived observation only; never saved or hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParticleStoreCounts {
    pub systems: usize,
    pub particles: usize,
}

impl ParticleSystemStore {
    /// Count live particle systems and particles across shared, detached,
    /// presentation and Ares storage. Derived observation only.
    pub fn counts(&self) -> ParticleStoreCounts {
        let system_particles = |sys: &ParticleSystem| {
            sys.particles.len()
                + sys
                    .ares
                    .as_ref()
                    .map_or(0, |ext| ext.particles().len() + ext.smoke().len())
        };
        let shared_particles: usize = self.systems.values().map(system_particles).sum();
        let detached_particles = self
            .detached_particles
            .values()
            .filter(|particle| particle.draws())
            .count();
        let presented_particles: usize =
            self.presented.systems.values().map(system_particles).sum();
        ParticleStoreCounts {
            systems: self.systems.len() + self.presented.systems.len(),
            particles: shared_particles + detached_particles + presented_particles,
        }
    }

    pub(crate) fn gas_cloud_system(&self) -> Option<u64> {
        self.gas_cloud_system
    }

    /// Live `GasCloudSys` gas particle density on one cell (currently
    /// simulated particles whose cell is `(x, y)`; marked deleted excluded).
    /// A read-only projection for the StandardPlayer gas-cell properties; it
    /// never exposes particle ids, owners, source weapons or hidden cells.
    pub fn gas_cloud_density_at(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        x: u16,
        y: u16,
    ) -> i32 {
        let count = self.live_gas_cloud_cells(rules)
            .filter(|&cell| cell == (x, y))
            .count();
        i32::try_from(count).unwrap_or(i32::MAX)
    }

    /// Native read-only stream of live GasCloudSys particle cells (one cell
    /// per particle, not one per occupied cell). The caller must apply its
    /// visibility gate; this is not a guest API or a map visibility claim.
    /// Both direct reads and bounded seat-query aggregation use this predicate.
    pub fn live_gas_cloud_cells<'a>(
        &'a self,
        rules: &'a crate::rules::ruleset::RuleSet,
    ) -> impl Iterator<Item = (u16, u16)> + 'a {
        self.gas_cloud_system
            .and_then(|id| self.get(id))
            .into_iter()
            .flat_map(|system| system.particles.iter())
            .filter_map(move |particle| {
                if particle.marked_for_deletion()
                    || rules.particle_type(particle.type_id).behaves_like
                        != ParticleBehavesLike::Gas
                {
                    return None;
                }
                Some((
                    u16::try_from(particle.coords.x >> 8).ok()?,
                    u16::try_from(particle.coords.y >> 8).ok()?,
                ))
            })
    }

    /// Test-support: install one live GasCloudSys with synthetic Gas particles
    /// at the given cells. Used only to exercise positive gas-cell reads;
    /// real gameplay creates the system through scenario setup/Ares gas spawn.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_gas_cloud_for_test(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        cells: &[((u16, u16), usize)],
    ) -> Option<u64> {
        let gas_type = (0..rules.particle_type_count())
            .map(|i| ParticleTypeId(i as u32))
            .find(|id| rules.particle_type(*id).behaves_like == ParticleBehavesLike::Gas)?;
        let id = self.systems.keys().next_back().copied().unwrap_or(0).saturating_add(1);
        let mut sys = ParticleSystem::test_fixture(id, ParticleSystemTypeId(0), IVec3::ZERO);
        let mut next_stable = 1u64;
        for &((x, y), count) in cells {
            for _ in 0..count {
                let mut particle = Particle::test_fixture(
                    gas_type,
                    IVec3::new(i32::from(x) << 8, i32::from(y) << 8, 0),
                );
                particle.stable_id = next_stable;
                next_stable += 1;
                sys.particles.push(particle);
            }
        }
        self.insert(sys);
        self.gas_cloud_system = Some(id);
        Some(id)
    }

    /// Test-support: mark the first fixture particle for deletion without
    /// physically removing it from the system.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_first_gas_fixture_particle_deleted(&mut self, system_id: u64) -> bool {
        let Some(particle) = self.systems.get_mut(&system_id)
            .and_then(|system| system.particles.first_mut()) else { return false };
        particle.marked_for_deletion = true;
        true
    }

    /// Test-support: append one non-Gas particle at `cell` to an existing test
    /// system, to prove gas-cell density ignores other particle behaviours.
    #[cfg(any(test, feature = "test-support"))]
    pub fn push_non_gas_particle_for_test(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        system_id: u64,
        cell: (u16, u16),
    ) -> bool {
        let Some(non_gas) = (0..rules.particle_type_count())
            .map(|i| ParticleTypeId(i as u32))
            .find(|id| rules.particle_type(*id).behaves_like != ParticleBehavesLike::Gas)
        else {
            return false;
        };
        let Some(sys) = self.systems.get_mut(&system_id) else {
            return false;
        };
        let next = sys.particles.iter().map(|p| p.stable_id).max().unwrap_or(0).saturating_add(1);
        let mut particle = Particle::test_fixture(
            non_gas,
            IVec3::new(i32::from(cell.0) << 8, i32::from(cell.1) << 8, 0),
        );
        particle.stable_id = next;
        sys.particles.push(particle);
        true
    }

    /// `DispatchPointerExpiredCleanup @ 0x007258D0` (`0x0072590E..0x0072591F`):
    /// the gas cloud (`0x00A8ED78`) lets go of a system whose expiry is
    /// announced, before any listener runs. What the next gas particle does
    /// then is VERA's own: see the residual on `spawn_gas_particle`.
    pub(crate) fn expire_gas_cloud_system(&mut self, expired_id: u64) {
        if self.gas_cloud_system == Some(expired_id) {
            self.gas_cloud_system = None;
        }
    }
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    /// SystemPointerExpired62FE90: target+E4 only clears; owner+E0
    /// clears and ends emission, independently of the broadcast control byte.
    /// Whether the system changed.
    pub(crate) fn pointer_expired(&mut self, listener: u64, expired: u64) -> bool {
        let Some(sys) = self.get_mut(listener) else {
            return false;
        };
        let detached = sys.remove_expired_child(expired);
        let mut changed = detached.is_some();
        if sys.target_ref == Some(crate::sim::combat::TargetKind::Entity(expired)) {
            sys.target_ref = None;
            changed = true;
        }
        if sys.owner_entity == Some(expired) {
            sys.owner_entity = None;
            sys.done_spawning = true;
            changed = true;
        }
        if sys.owner_anim == Some(expired) {
            sys.owner_anim = None;
            sys.done_spawning = true;
            changed = true;
        }
        if let Some(particle) = detached {
            // Removing a native pointer from +BC does not run a destructor.
            // Retain the uniquely owned body without inventing UnInit or
            // queueing work; both broadcast controls use this same callback.
            self.retain_detached_particle(particle);
        }
        changed
    }

    pub(crate) fn enter_limbo(&mut self, id: u64) {
        if let Some(sys) = self.get_mut(id) {
            sys.alive = false;
            sys.in_limbo = true;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u64, &ParticleSystem)> + '_ {
        self.systems.iter()
    }

    /// Bodies eligible for an existing AIR Display entry. A detached live
    /// Particle remains allocated and drawable until its own Limbo/UnInit;
    /// dead queued bodies retain identity but contribute no drawing body.
    pub fn display_particles(&self) -> impl Iterator<Item = (Option<&ParticleSystem>, &Particle)> {
        self.systems
            .values()
            .flat_map(|system| {
                system
                    .particles
                    .iter()
                    .map(move |particle| (Some(system), particle))
            })
            .chain(
                self.detached_particles
                    .values()
                    .filter(|particle| particle.draws())
                    .map(|particle| (None, &particle.body)),
            )
    }

    /// [`Self::display_particles`] as each particle's id and place, in the
    /// same order. [`Self::display_particle_at`] finds one again.
    pub fn display_particle_places(
        &self,
    ) -> impl Iterator<Item = (u64, DisplayParticlePlace)> + '_ {
        self.systems
            .iter()
            .flat_map(|(&system, body)| {
                body.particles
                    .iter()
                    .enumerate()
                    .map(move |(index, particle)| {
                        (
                            particle.stable_id,
                            DisplayParticlePlace::InSystem { system, index },
                        )
                    })
            })
            .chain(
                self.detached_particles
                    .iter()
                    .filter(|(_, particle)| particle.draws())
                    .map(|(&id, _)| (id, DisplayParticlePlace::Detached)),
            )
    }

    /// The presentation systems ([`PresentedSystems`]), in the order they
    /// were made. The picture draws each where Display would hold it
    /// (`Simulation::picture_draw_order`).
    pub fn presented_systems(&self) -> impl Iterator<Item = (u64, &ParticleSystem)> + '_ {
        self.presented
            .systems
            .iter()
            .map(|(&id, system)| (id, system))
    }

    /// The presentation systems' particles as each one's id and place, as
    /// [`Self::display_particle_places`] gives the shared ones.
    pub fn presented_particle_places(
        &self,
    ) -> impl Iterator<Item = (u64, DisplayParticlePlace)> + '_ {
        self.presented.systems.iter().flat_map(|(&system, body)| {
            body.particles
                .iter()
                .enumerate()
                .map(move |(index, particle)| {
                    (
                        particle.stable_id,
                        DisplayParticlePlace::InSystem { system, index },
                    )
                })
        })
    }

    /// Display particle `id` at `place`, as [`Self::display_particles`]
    /// gives it, or `None` when it is no longer there. A presentation
    /// particle is found at its place too ([`Self::presented_particle_places`]).
    pub fn display_particle_at(
        &self,
        id: u64,
        place: DisplayParticlePlace,
    ) -> Option<(Option<&ParticleSystem>, &Particle)> {
        match place {
            DisplayParticlePlace::InSystem { system, index } => {
                let system = self.get(system)?;
                let particle = system
                    .particles
                    .get(index)
                    .filter(|particle| particle.stable_id == id)?;
                Some((Some(system), particle))
            }
            DisplayParticlePlace::Detached => self
                .detached_particles
                .get(&id)
                .filter(|particle| particle.draws())
                .map(|particle| (None, &particle.body)),
        }
    }

    /// System `id`, shared or presentation ([`is_presented_particle_id`]).
    pub fn get(&self, id: u64) -> Option<&ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.get(&id);
        }
        self.systems.get(&id)
    }

    /// Whether presentation particles are being made or run
    /// ([`crate::sim::particles::spawn::begin_presenting_particles`]).
    pub(crate) fn presenting(&self) -> bool {
        self.presented.running
    }

    /// Start or end a run of presentation particles, answering whether one
    /// was already going ([`crate::sim::particles::spawn::begin_presenting_particles`]).
    pub(crate) fn set_presenting(&mut self, running: bool) -> bool {
        std::mem::replace(&mut self.presented.running, running)
    }

    /// The presentation particles' stream ([`Simulation::particle_stream`]).
    pub(crate) fn presented_rng(&mut self) -> &mut SimRng {
        &mut self.presented.rng
    }

    /// The next presentation system's or particle's unique id and id.
    pub(crate) fn next_presented_identity(&mut self) -> (i32, u64) {
        let presented = &mut self.presented;
        let unique_id = presented.next_unique_id;
        presented.next_unique_id = unique_id.wrapping_add(1);
        let id = presented.next_id;
        presented.next_id += 1;
        (unique_id, id)
    }

    /// System `id` and the stream its particles' draws take: `scenario`, or
    /// while presentation particles run, theirs ([`Simulation::particle_stream`]).
    pub(crate) fn system_and_rng_mut<'a>(
        &'a mut self,
        id: u64,
        scenario: &'a mut SimRng,
    ) -> Option<(&'a mut ParticleSystem, &'a mut SimRng)> {
        let Self {
            systems,
            links,
            presented,
            ..
        } = self;
        let rng = if presented.running {
            &mut presented.rng
        } else {
            scenario
        };
        let system = if is_presented_particle_id(id) {
            presented.systems.get_mut(&id)?
        } else {
            let system = systems.get_mut(&id)?;
            links.changing(id, Some(system));
            system
        };
        Some((system, rng))
    }

    fn return_presented_walk(&mut self, mut walk: Vec<smoke::PresentedVisit>) {
        walk.clear();
        self.presented.walk = walk;
    }

    /// A presentation system leaves at once: nothing lists it, and no Logic,
    /// Display or pending-delete slot holds it.
    pub(crate) fn retire_presented(&mut self, id: u64) {
        let presented = &mut self.presented;
        let Some(system) = presented.systems.remove(&id) else {
            return;
        };
        for object in system.named_objects().into_iter().flatten() {
            if let std::collections::hash_map::Entry::Occupied(mut entry) =
                presented.names.entry(object)
            {
                let ids = entry.get_mut();
                if let Some(pos) = ids.iter().position(|&existing| existing == id) {
                    ids.swap_remove(pos);
                }
                if ids.is_empty() {
                    entry.remove();
                }
            }
        }
        // Clear the damage-smoke owner link when the smoke ends.
        if let Some(owner) = presented.damage_smoke_owners.remove(&id) {
            presented.damage_smoke.remove(&owner);
        }
    }

    /// Deliver object `expired`'s expiry to any presentation systems naming it.
    pub(crate) fn presented_pointer_expired(&mut self, expired: u64) {
        let Some(systems) = self.presented.names.remove(&expired) else {
            return;
        };
        for system in systems {
            self.pointer_expired(system, expired);
        }
    }

    /// The presentation damage smoke `owner` has
    /// ([`crate::sim::particles::spawn::maintain_damage_smoke_after_receive`]).
    pub(crate) fn presented_damage_smoke(&self, owner: u64) -> Option<u64> {
        self.presented.damage_smoke.get(&owner).copied()
    }

    /// Record presentation system `system` as `owner`'s damage smoke.
    pub(crate) fn link_presented_damage_smoke(&mut self, owner: u64, system: u64) {
        self.presented.damage_smoke.insert(owner, system);
        self.presented.damage_smoke_owners.insert(system, owner);
    }

    /// FireAt's `+0x304` store (`0x006FF1A7`) of the system it just built.
    pub(crate) fn link_to_owner_fire_slot(&mut self, id: u64) {
        if let Some(system) = self.get_mut(id) {
            system.owner_fire_link = true;
        }
    }

    /// The presentation store handles its own owner and target links.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.get_mut(&id);
        }
        let sys = self.systems.get_mut(&id)?;
        self.links.changing(id, Some(sys));
        Some(sys)
    }

    pub(crate) fn retain_detached_particle(&mut self, particle: Particle) -> u64 {
        let id = particle.stable_id();
        assert!(
            self.detached_particles
                .insert(
                    id,
                    DetachedParticle {
                        body: particle,
                        object_alive: true,
                        in_limbo: false,
                    },
                )
                .is_none(),
            "particle {id} detached twice"
        );
        id
    }

    pub(crate) fn finish_particle_retirement(&mut self, id: u64) {
        self.detached_particles
            .get_mut(&id)
            .expect("UnInit retains the particle through its callbacks")
            .object_alive = false;
    }

    /// Read Object+90 (Alive), then Object+81 (InLimbo) through this owner.
    pub(crate) fn detached_particle_lifecycle(&self, id: u64) -> Option<(bool, bool)> {
        self.detached_particles
            .get(&id)
            .map(|particle| (particle.object_alive, particle.in_limbo))
    }

    pub(crate) fn enter_particle_limbo(&mut self, id: u64) {
        self.detached_particles
            .get_mut(&id)
            .expect("Particle Limbo retains its body")
            .in_limbo = true;
    }

    pub(crate) fn detached_particle(&self, id: u64) -> Option<(&Particle, bool)> {
        self.detached_particles
            .get(&id)
            .map(|retired| (&retired.body, retired.object_alive))
    }

    /// Every particle: the detached ones, then each system's.
    pub(crate) fn all_particles(&self) -> impl Iterator<Item = &Particle> {
        self.detached_particles
            .values()
            .map(|retired| &retired.body)
            .chain(
                self.systems
                    .values()
                    .flat_map(|system| system.particles.iter()),
            )
    }

    /// The particle `id`, detached or still in its system. Systems keep no
    /// index of their particles, so this walks them.
    pub(crate) fn particle(&self, id: u64) -> Option<&Particle> {
        self.detached_particles
            .get(&id)
            .map(|retired| &retired.body)
            .or_else(|| {
                self.systems
                    .values()
                    .flat_map(|system| system.particles.iter())
                    .find(|particle| particle.stable_id == id)
            })
    }

    /// Read-only identity/body view for hashing, snapshot validation and the
    /// common finalizer. The represented ordinary Particle has null base
    /// pointer-expiry fields, so it names no ids in the derived listener index.
    pub(crate) fn detached_particles(
        &self,
    ) -> impl ExactSizeIterator<Item = (u64, &Particle, bool, bool)> {
        self.detached_particles
            .iter()
            .map(|(&id, retired)| (id, &retired.body, retired.object_alive, retired.in_limbo))
    }

    pub(crate) fn finalize_particle(&mut self, id: u64) -> Option<Particle> {
        self.detached_particles
            .remove(&id)
            .map(|retired| retired.body)
    }

    /// Insert a system whose identity was assigned by the object substrate,
    /// or a new presentation system with its own
    /// ([`Self::next_presented_identity`]), which then hears the expiry of the
    /// objects it names. Those only lose names later, so its tick's round
    /// trip ([`Self::reinsert_after_tick`]) leaves the index as it is.
    pub(crate) fn insert(&mut self, sys: ParticleSystem) -> u64 {
        let id = sys.stable_id;
        if is_presented_particle_id(id) {
            for object in sys.named_objects().into_iter().flatten() {
                let ids = self.presented.names.entry(object).or_default();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        self.put(sys)
    }

    /// Replace the links together with the shared system.
    fn put(&mut self, sys: ParticleSystem) -> u64 {
        let id = sys.stable_id;
        debug_assert_ne!(id, 0, "particle system requires an assigned stable id");
        if is_presented_particle_id(id) {
            self.presented.systems.insert(id, sys);
            return id;
        }
        let old = self.systems.insert(id, sys);
        self.links.changing(id, old.as_ref());
        id
    }

    /// Capture the original child ids in storage order. A full walk uses
    /// the index in this list as the first place to look after a callback.
    /// A filtered cleanup only needs ids. Both visit the newest child first.
    fn take_walk(&mut self, system: u64, keep: impl Fn(&Particle) -> bool) -> Option<Vec<u64>> {
        let particles = &self.systems.get(&system)?.particles;
        let mut walk = std::mem::take(&mut self.walk_scratch);
        walk.extend(
            particles
                .iter()
                .filter(|p| keep(p))
                .map(Particle::stable_id),
        );
        Some(walk)
    }

    /// Nested callbacks can borrow another buffer. Retain the larger one.
    fn return_walk(&mut self, mut walk: Vec<u64>) {
        walk.clear();
        if walk.capacity() > self.walk_scratch.capacity() {
            self.walk_scratch = walk;
        }
    }

    /// Resolve a child across synchronous callbacks which may append or compact
    /// its system. The ordinary store keeps the system's display identity live.
    pub(crate) fn particle_for_tick(&self, system: u64, index: usize, id: u64) -> Option<Particle> {
        let particles = &self.get(system)?.particles;
        particles
            .get(index)
            .filter(|p| p.stable_id() == id)
            .or_else(|| particles.iter().find(|p| p.stable_id() == id))
            .cloned()
    }

    /// Commit only the original child, preserving callback appends/removals.
    pub(crate) fn commit_particle_tick(&mut self, system: u64, index: usize, updated: Particle) {
        if let Some(sys) = self.get_mut(system) {
            let slot = if sys
                .particles
                .get(index)
                .is_some_and(|p| p.stable_id() == updated.stable_id())
            {
                Some(index)
            } else {
                sys.particles
                    .iter()
                    .position(|p| p.stable_id() == updated.stable_id())
            };
            if let Some(slot) = slot {
                sys.particles[slot] = updated;
            }
        }
    }

    /// Temporarily take a system while its AI owns `&mut Simulation`.
    pub(crate) fn take_for_tick(&mut self, id: u64) -> Option<ParticleSystem> {
        self.remove(id)
    }

    /// Reinsert a system after the temporary tick ownership round-trip.
    pub(crate) fn reinsert_after_tick(&mut self, sys: ParticleSystem) {
        debug_assert!(
            sys.stable_id > 0,
            "reinsert requires a previously-assigned stable_id"
        );
        self.put(sys);
    }

    /// Physical removal boundary used only by the shared pending-delete finalizer.
    pub(crate) fn finalize_remove(&mut self, id: u64) -> Option<ParticleSystem> {
        debug_assert_ne!(
            self.gas_cloud_system,
            Some(id),
            "a system's expiry is announced before its removal"
        );
        self.remove(id)
    }

    fn remove(&mut self, id: u64) -> Option<ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.remove(&id);
        }
        let removed = self.systems.remove(&id);
        if let Some(old) = &removed {
            self.links.removed(id, old);
        }
        removed
    }

    pub(crate) fn contains_key(&self, id: u64) -> bool {
        self.systems.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.systems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }
}

impl Simulation {
    /// Read-only access for presentation and deterministic state folding.
    pub fn particle_systems(&self) -> &ParticleSystemStore {
        &self.substrate.particle_systems
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn fake_system(stable_id: u64) -> ParticleSystem {
        ParticleSystem::test_fixture(stable_id, ParticleSystemTypeId(0), IVec3::ZERO)
    }

    #[test]
    fn external_links_follow_system_edits_removal_and_restore_without_indexing_children() {
        use crate::sim::combat::TargetKind;
        let mut store = ParticleSystemStore::default();
        let ids = [63, 7, 42];
        for id in ids {
            let mut sys = fake_system(id);
            sys.owner_entity = Some(2);
            sys.target_ref = Some(TargetKind::Entity(2));
            sys.particles = (0..256)
                .map(|i| {
                    let mut p = Particle::test_fixture(ParticleTypeId(0), IVec3::ZERO);
                    p.stable_id = id * 1000 + i;
                    p
                })
                .collect();
            store.insert(sys);
        }
        let listeners = |store: &mut ParticleSystemStore, id| {
            store.external_listeners(id).collect::<Vec<_>>()
        };
        assert_eq!(listeners(&mut store, 2), [7, 42, 63]);
        assert!(listeners(&mut store, 7003).is_empty());
        store.get_mut(42).unwrap().owner_entity = Some(3);
        store.get_mut(42).unwrap().target_ref = Some(TargetKind::Entity(4));
        let body = store.take_for_tick(63).unwrap();
        assert_eq!(listeners(&mut store, 2), [7]);
        store.reinsert_after_tick(body);
        assert_eq!(listeners(&mut store, 2), [7, 63]);
        assert_eq!(listeners(&mut store, 3), [42]);
        assert_eq!(listeners(&mut store, 4), [42]);
        assert!(store.pointer_expired(42, 4));
        assert!(listeners(&mut store, 4).is_empty());
        assert_eq!(listeners(&mut store, 3), [42]);
        assert!(store.pointer_expired(7, 7003));
        assert!(store.detached_particle(7003).is_some());
        assert!(listeners(&mut store, 7003).is_empty());
        assert_eq!(listeners(&mut store, 2), [7, 63]);
        store.insert(fake_system(7));
        assert_eq!(listeners(&mut store, 2), [63]);
        for id in ids {
            store.get_mut(id).unwrap().owner_entity = Some(5);
        }
        assert_eq!(listeners(&mut store, 2), [63], "the target still names 2");
        assert!(listeners(&mut store, 3).is_empty());
        assert_eq!(listeners(&mut store, 5), [7, 42, 63]);
        let mut copy = store.clone();
        assert_eq!(listeners(&mut copy, 5), [7, 42, 63]);
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let mut restored: ParticleSystemStore =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(listeners(&mut restored, 5), [7, 42, 63]);
        assert_eq!(crate::util::save_codec::serialize(&restored).unwrap(), bytes);
        let _ = restored.get_mut(63).unwrap();
        restored.finalize_remove(63).unwrap();
        assert_eq!(listeners(&mut restored, 5), [7, 42]);
        assert_eq!(listeners(&mut store, 5), [7, 42, 63]);
    }

    #[test]
    fn zero_max_ec_constructs_without_a_lifetime_draw() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let rng_before = sim.scenario_rng.logical_state();
        let particle = Particle::new(
            ParticleTypeId(0),
            IVec3::ZERO,
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        assert_eq!(particle.lifetime_remaining(), 0);
        assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    }

    #[test]
    fn presentation_smoke_workers_match_ordered_motion_expiry_and_random_streams() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=11\nVelocity=7.25\nDeacc=0.052\nWindEffect=1\n\
                 [ParticleSystems]\n0=PuffSys\n1=PuffSparks\n\
                 [PuffSys]\nBehavesLike=Smoke\nHoldsWhat=Puff\nSpawnFrames=3\nSpawnCutoff=99\nLifetime=26\n\
                 [PuffSparks]\nBehavesLike=Spark\nHoldsWhat=Puff\nParticleCap=6\n\
                 SparkSpawnFrames=1\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
        for i in 0..151 {
            let name = if i % 21 == 0 { "PuffSparks" } else { "PuffSys" };
            crate::sim::particles::spawn::spawn_effect_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &sim.effect_anims,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &mut sim.alpha_shapes,
                rules.ps_type_id_by_name(name).unwrap(),
                IVec3::new(0x880, 0x880, 0),
                None,
                None,
                IVec3::ZERO,
                None,
                &rules,
            );
        }
        let mut ordered = sim.clone();
        let mut drift_seen = false;
        for frame in 1..=48 {
            for (scene, batch) in [(&mut sim, true), (&mut ordered, false)] {
                scene.session.set_binary_frame_for_test(frame);
                scene.visit_presented_systems(&rules, batch);
            }
            if frame == 5 {
                let inputs = smoke::SmokeFrame {
                    terrain: sim.map.resolved_terrain.as_ref(),
                    entities: &sim.substrate.entities,
                    anims: &sim.substrate.anims,
                    voxels: &sim.substrate.voxel_anims,
                    terrain_objects: &sim.terrain_objects,
                    rules: &rules,
                    frame: 7,
                };
                let mut copy = sim.substrate.particle_systems.clone();
                drift_seen = copy
                    .prepare_presented(&inputs, true)
                    .iter()
                    .any(|visit| matches!(visit, smoke::PresentedVisit::Drift(_)));
            }
            let bytes = |s: &Simulation| {
                let systems: Vec<_> = s.particle_systems().presented_systems().collect();
                crate::util::save_codec::serialize(&systems).unwrap()
            };
            assert!(
                bytes(&sim) == bytes(&ordered),
                "smoke diverged on frame {frame}"
            );
            assert_eq!(
                sim.substrate.particle_systems.presented.rng.logical_state(),
                ordered
                    .substrate
                    .particle_systems
                    .presented
                    .rng
                    .logical_state()
            );
            assert_eq!(
                sim.scenario_rng.logical_state(),
                ordered.scenario_rng.logical_state()
            );
        }
        assert!(drift_seen);
    }

    /// A presentation system's particles take every draw from the
    /// presentation stream (`Simulation::particle_stream`): their
    /// constructors', a Smoke system's children's AI, and the Smoke arm of a
    /// Spark system's dispatch, which a mod may author. Scenario's stream
    /// stays as it was.
    #[test]
    fn presentation_particles_draw_only_their_own_stream() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=80\n\
                 [ParticleSystems]\n0=PuffSys\n1=PuffSparks\n\
                 [PuffSys]\nBehavesLike=Smoke\nHoldsWhat=Puff\nSpawnFrames=1\n\
                 [PuffSparks]\nBehavesLike=Spark\nHoldsWhat=Puff\nParticleCap=6\n\
                 SparkSpawnFrames=1\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
        for name in ["PuffSys", "PuffSparks"] {
            crate::sim::particles::spawn::spawn_effect_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &sim.effect_anims,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &mut sim.alpha_shapes,
                rules.ps_type_id_by_name(name).unwrap(),
                IVec3::new(0x880, 0x880, 0),
                None,
                None,
                IVec3::ZERO,
                None,
                &rules,
            );
        }
        let scenario = sim.scenario_rng.logical_state();
        // Smoke draws on odd frames; the smoke's first visit makes its puff.
        for frame in [1, 3] {
            sim.session.set_binary_frame_for_test(frame);
            sim.advance_presented_particle_systems(&rules);
        }
        let held: Vec<_> = sim
            .particle_systems()
            .presented_systems()
            .map(|(_, system)| system.particles().len())
            .collect();
        assert!(held.len() == 2 && !held.contains(&0), "{held:?}");
        assert_eq!(sim.scenario_rng.logical_state(), scenario);
    }

    /// Gas drift (`0x0062BD93..0x0062BE05`) takes each draw's absolute value
    /// before testing or dividing it: a raw i32::MIN third draw is a delta of
    /// -3, which the clamp holds at -2.
    #[test]
    fn an_int_min_gas_drift_draw_drifts_the_other_way() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let mut particle = Particle::new(
            ParticleTypeId(0),
            IVec3::new(0x800, 0x800, 0),
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        sim.scenario_rng = crate::sim::rng::SimRng::with_next_draws_for_test(&[0, 0, 0x8000_0000]);
        sim.session.set_binary_frame_for_test(0);

        let _ = gas::tick_particle(
            &mut particle,
            &mut sim,
            &rules,
            None,
            None,
            crate::sim::world::UninitContext::new(&rules),
            None,
        );

        assert_eq!((particle.drift_x, particle.drift_y), (-2, 0));
    }

    /// `0x0072590E..0x0072591F`: announcing the gas cloud's expiry lets go of
    /// it at once, not when the drained system is removed.
    #[test]
    fn a_retired_gas_cloud_lets_go_before_its_removal() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n\
                 [ParticleSystems]\n0=GasCloudSys\n\
                 [GasCloudSys]\nBehavesLike=Gas\nHoldsWhat=GasP\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let first = crate::sim::particles::gas::initialize_gas_cloud_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .unwrap();
        sim.substrate
            .particle_systems
            .get_mut(first)
            .unwrap()
            .done_spawning = true;

        sim.retire_particle_system(first, crate::sim::world::UninitContext::new(&rules));

        assert!(
            sim.particle_systems().contains_key(first),
            "not drained yet"
        );
        assert_eq!(sim.particle_systems().gas_cloud_system(), None);
    }

    #[test]
    fn serde_roundtrip_preserves_authoritative_system_state() {
        let mut store = ParticleSystemStore::new();
        let mut system = fake_system(23);
        system.coords = IVec3::new(-17, 29, 43);
        system.target_coords = IVec3::new(101, -202, 303);
        system.particles.push({
            let mut particle = Particle::test_fixture(ParticleTypeId(4), IVec3::new(1, 2, 3));
            particle.origin = IVec3::new(7, 8, 9);
            particle.direction = [NativeF32Bits::from_bits(0x3f80_0000); 3];
            particle.velocity = NativeF32Bits::from_bits(0x4000_0000);
            particle.lifetime_remaining = 31;
            particle.damage_counter = 5;
            particle.state_ai_advance = 2;
            particle.animation_state = 3;
            particle.translucency = 4;
            particle.drift_x = -1;
            particle.drift_y = 2;
            particle.drift_z = -3;
            particle.prev_delta = [4; 3];
            particle.stable_id = 24;
            particle.native_unique_id = -25;
            particle
        });
        store.insert(system);

        let bytes = crate::util::save_codec::serialize(&store).expect("serialize particle systems");
        let restored: ParticleSystemStore =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize particle systems");
        let restored = restored.get(23).expect("system survives roundtrip");

        assert_eq!(restored.coords, IVec3::new(-17, 29, 43));
        assert_eq!(restored.target_coords, IVec3::new(101, -202, 303));
        assert_eq!(restored.particles.len(), 1);
        assert_eq!(restored.particles[0].origin, IVec3::new(7, 8, 9));
        assert_eq!(restored.particles[0].stable_id(), 24);
        assert_eq!(restored.particles[0].native_unique_id(), -25);
        assert_eq!(restored.particles[0].velocity().bits(), 0x4000_0000);
    }
}
