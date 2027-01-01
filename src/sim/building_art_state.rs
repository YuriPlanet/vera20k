//! A building's art state: its animation slots, damage stage, tint sample,
//! turret animation and storage, which `building_art` advances.

use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tiberium_storage_state::TiberiumStore;
use crate::sim::superweapon::invulnerability_state::InvulnerabilityState;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits, NativeF64Bits};

/// The number of AnimClass slots a Building holds (Building+55C).
pub const BUILDING_ANIM_SLOTS: usize = 21;

/// A Building's animation art, owned by `building_art`: its 21 AnimClass slots
/// (Building+55C), their effect-replay marks (+5B0), the damaged-art flag
/// (+6E6), its StorageClass art, the Stuff flag (+6EA) and the
/// OnConstructionComplete guard (+6E4).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingArt {
    /// Building+5FC, initialized to -1 by43B768/43B7BF. This is the
    /// WallTower upgrade image variant, not Techno's gunner turret index.
    wall_tower_variant: i32,
    /// Retained Building+6E6 animation-transition flag (saved454469).
    /// Selfheal and arbitrary health writes do not refresh this value.
    damage_state_active: bool,
    /// Building+55C's 21 retained AnimClass references. AnimStore owns the
    /// animation objects and their scheduler/timers; these are slot identities.
    anim_slots: [Option<u64>; BUILDING_ANIM_SLOTS],
    /// Building+5B0: effect slots marked for replay by4547C0, cleared by4545D0.
    anim_effect_replay: [bool; BUILDING_ANIM_SLOTS],
    /// Retained raw StorageClass slots and last refinery animation tier.
    /// Only the tier (+6F0) is art. The amounts are TechnoClass+0x33C, whose
    /// native writers are economy code (the sale payout 44A232,
    /// DestructionEffects 441B30, House spend and transfer); no Rust code
    /// writes them yet, and the art reads them. Porting such a writer moves
    /// the amounts to its owner.
    storage: BuildingStorage,
    /// Building+6EA, constructor43B996 true; distinct from operational6C8.
    /// Its other native writers (ChangeOwner 4484C6, ReadScenarioBuildings
    /// 44FC80, GoOnline 452260, EnableStuff 452410, DisableStuff 452480) also
    /// share the light/gap/animation owner. Their CloakGenerator tails
    /// belong to `world::cloak_generator`; the dormant LaserFencePost tail
    /// requires its separate mechanism.
    stuff_enabled: bool,
    /// Building+6E4: OnConstructionComplete's one-time allocation guard.
    actually_placed: bool,
    /// VERA: the roof/front art choice a factory Unload keeps from its start.
    /// gamemd's DrawIt re-reads radio contact 0 every frame
    /// (`0x0043D33F..0x0043D381`), so a Floating Disc that releases it before
    /// the door closes shows the front door opening again. Not saved, so the
    /// save layout stays: a game loaded mid-Unload draws gamemd's choice for
    /// the rest of that Unload.
    #[serde(skip)]
    factory_unload_roof: Option<bool>,
    /// Phobos `BuildingExt` turret-animation phase (`TurretAnimIdleFrame`,
    /// `TurretAnimFiringFrame`, `TurretAnimRateTick`). It is a presentation
    /// cache advanced by `BuildingClass_AnimationAI_TurretAnim` (`0x451242`)
    /// and started by `BuildingClass_Mission_Attack_TurretAnim` (`0x44B6C7`);
    /// it never decides a gameplay rule, so it stays out of saves and the
    /// world hash. A load starts from the idle block again.
    #[serde(skip)]
    turret_anim: TurretAnimState,
    /// Presentation-only slot-9 turret animation frame computed by
    /// `TurretAnimState::frame` when Phobos is active. Kept separate from
    /// `AnimRuntime.current_frame` (which stays on the deterministic facing
    /// frame) so save/load never diverges `Simulation::state_hash()`.
    #[serde(skip)]
    turret_anim_draw_frame: Option<i32>,
    /// Ares BuildingExt `FreeUnits_Done` (`+0xC`): a Place has reached the
    /// free-unit block (BuildingClass_Place_SkipFreeUnits, `10036860`).
    #[serde(default)]
    free_units_done: bool,
    /// Derived draw cache from UpdateAnimation, before this object's Techno
    /// tint updates. Never read by simulation decisions or the world hash.
    #[serde(default)]
    tint_sample: Option<BuildingTintSample>,
}

/// Phobos `BuildingExt` turret animation state, copied from
/// `src/Ext/Building/Body.h` (`TurretAnimIdleFrame`, `TurretAnimFiringFrame`,
/// `TurretAnimRateTick`; serialized by `BuildingExt::Serialize`, body.cpp).
/// `firing_frame == None` is Phobos' `-1`. The frame block order and
/// advancement follow `BuildingExt::GetTurretFrame`
/// (`src/Ext/Building/Body.cpp`): Idle, LowPowerIdle, Firing,
/// LowPowerFiring, each block `32 * frames` long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurretAnimState {
    idle_frame: i32,
    firing_frame: Option<i32>,
    rate_tick: i32,
}

impl Default for TurretAnimState {
    fn default() -> Self {
        Self {
            idle_frame: 0,
            firing_frame: None,
            rate_tick: 0,
        }
    }
}

impl TurretAnimState {
    /// `BuildingClass_Mission_Attack_TurretAnim` starts the firing block when
    /// the weapon passes the native FireAt call (`0x44B6D0`). An already
    /// running block is not restarted, matching Phobos' `FiringFrame` test.
    pub fn begin_firing(&mut self, frames_per_facing: i32) -> bool {
        if frames_per_facing <= 0 || self.firing_frame.is_some() {
            return false;
        }
        self.firing_frame = Some(0);
        self.rate_tick = 0;
        true
    }

    /// `BuildingExt::GetTurretFrame`: pick the block from the current phase
    /// and power state, capture the frame to draw before advancing the
    /// block's own tick, then advance at most one frame.
    pub fn frame(&mut self, shape_facing: i32, low_power: bool, object: &ObjectType) -> i32 {
        let idle_frames = object.turret_anim_idle_frames.max(0);
        let low_power_idle_frames = object.turret_anim_low_power_idle_frames.max(0);
        let firing_frames = object.turret_anim_firing_frames.max(0);
        let low_power_firing_frames = object.turret_anim_low_power_firing_frames.max(0);
        let idle_block = 32_i32.saturating_mul(idle_frames);
        let low_power_idle_block = 32_i32.saturating_mul(low_power_idle_frames);
        let firing_block = 32_i32.saturating_mul(firing_frames);
        let firing = self.firing_frame.is_some();
        let (frames_per_facing, block_base, in_firing) = if low_power {
            if firing && low_power_firing_frames > 0 {
                (
                    low_power_firing_frames,
                    idle_block
                        .saturating_add(low_power_idle_block)
                        .saturating_add(firing_block),
                    true,
                )
            } else if low_power_idle_frames > 0 {
                (low_power_idle_frames, idle_block, false)
            } else {
                (idle_frames, 0, false)
            }
        } else if firing && firing_frames > 0 {
            (
                firing_frames,
                idle_block.saturating_add(low_power_idle_block),
                true,
            )
        } else {
            (idle_frames, 0, false)
        };
        if frames_per_facing <= 0 {
            return block_base;
        }
        let anim_frame = if in_firing {
            self.firing_frame.unwrap_or(0)
        } else if frames_per_facing > 1 {
            self.idle_frame
        } else {
            0
        };
        if in_firing || frames_per_facing > 1 {
            self.rate_tick = self.rate_tick.saturating_add(1);
            let rate = if in_firing {
                object.turret_anim_firing_rate.max(1)
            } else {
                object.turret_anim_idle_rate.max(1)
            };
            if self.rate_tick >= rate {
                self.rate_tick = 0;
                if in_firing {
                    let next = anim_frame.saturating_add(1);
                    if next >= frames_per_facing {
                        self.firing_frame = None;
                        self.idle_frame = 0;
                    } else {
                        self.firing_frame = Some(next);
                    }
                } else {
                    let next = anim_frame.saturating_add(1);
                    self.idle_frame = if next >= frames_per_facing { 0 } else { next };
                }
            }
        }
        block_base
            .saturating_add(shape_facing.saturating_mul(frames_per_facing))
            .saturating_add(anim_frame)
    }
}

/// Inputs to native BuildingClass::UpdateAnimation's relight at 00450A47.
/// Retain the pre-Techno values across save/load because the next render uses
/// them; the gameplay owners remain the entity's live tint and flash state.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingTintSample {
    frame: u32,
    flashed: bool,
    invulnerability: Option<InvulnerabilityState>,
    airstrike: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    airstrike_active: bool,
}

impl BuildingTintSample {
    pub fn frame(&self) -> u32 {
        self.frame
    }
    pub fn flashed(&self) -> bool {
        self.flashed
    }
    pub fn invulnerability(&self) -> Option<&InvulnerabilityState> {
        self.invulnerability.as_ref()
    }
    pub fn airstrike(&self) -> &crate::sim::superweapon::airstrike_tint::AirstrikeTintState {
        &self.airstrike
    }
    pub fn airstrike_active(&self) -> bool {
        self.airstrike_active
    }
}

impl BuildingArt {
    /// Grand_Opening publishes the placement (`0x00446A84`).
    pub fn mark_actually_placed(&mut self) {
        self.actually_placed = true;
    }

    /// The wall tower's art takes the variant its connections chose, in
    /// `building_art`'s wall tower update.
    pub fn connect_wall_tower(&mut self, variant: i32) {
        self.wall_tower_variant = variant;
    }

    /// Phobos' turret animation draws `frame` this frame.
    pub fn draw_turret_anim(&mut self, shape_facing: i32, low_power: bool, object: &ObjectType) {
        let frame = self.turret_anim.frame(shape_facing, low_power, object);
        self.turret_anim_draw_frame = Some(frame);
    }

    /// Without Phobos the turret animation keeps no draw frame.
    pub fn clear_turret_anim_draw(&mut self) {
        self.turret_anim_draw_frame = None;
    }

    /// An animation takes animation slot `slot`.
    pub fn occupy_anim_slot(&mut self, slot: u8, anim: u64) {
        self.anim_slots[usize::from(slot)] = Some(anim);
    }

    /// The animation in slot `slot` leaves it, answering which one it was.
    pub fn take_anim_slot(&mut self, slot: u8) -> Option<u64> {
        self.anim_slots[usize::from(slot)].take()
    }

    /// Slot `slot` is empty again.
    pub fn vacate_anim_slot(&mut self, slot: u8) {
        self.anim_slots[usize::from(slot)] = None;
    }

    /// The Stuff flag (`+0x6EA`) the admission computed.
    pub fn enable_stuff(&mut self, enabled: bool) {
        self.stuff_enabled = enabled;
    }

    /// A power restore replays slot `slot`'s effect once more.
    pub fn mark_anim_effect_replay(&mut self, slot: u8) {
        self.anim_effect_replay[usize::from(slot)] = true;
    }

    /// The replay was made.
    pub fn clear_anim_effect_replay(&mut self, slot: u8) {
        self.anim_effect_replay[usize::from(slot)] = false;
    }

    /// The refinery tier the art now shows (`+0x6F0`).
    pub fn show_refinery_tier(&mut self, tier: i32) {
        self.storage.refinery_tier = tier;
    }

    pub fn wall_tower_variant(&self) -> i32 {
        self.wall_tower_variant
    }

    pub fn set_factory_unload_roof(&mut self, roof: bool) {
        self.factory_unload_roof = Some(roof);
    }

    pub fn clear_factory_unload_roof(&mut self) {
        self.factory_unload_roof = None;
    }

    pub fn factory_unload_roof(&self) -> Option<bool> {
        self.factory_unload_roof
    }

    /// Presentation-only Phobos slot-9 turret frame, if computed on the last
    /// animation step.
    pub fn turret_anim_draw_frame(&self) -> Option<i32> {
        self.turret_anim_draw_frame
    }

    /// PowerDown451690's turret branch writes Building+5FC = -1 (4516EE).
    pub fn reset_wall_tower_variant(&mut self) {
        self.wall_tower_variant = -1;
    }

    /// The light a relight gives the slot anims
    /// ([`crate::sim::world::ObjectSubstrate::relight_building_anims`]).
    pub fn capture_tint_sample(
        &mut self,
        frame: u32,
        flashed: bool,
        invulnerability: Option<&InvulnerabilityState>,
        airstrike: &crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
        airstrike_active: bool,
    ) {
        self.tint_sample = Some(BuildingTintSample {
            frame,
            flashed,
            invulnerability: invulnerability.cloned(),
            airstrike: airstrike.clone(),
            airstrike_active,
        });
    }

    /// Whether [`Self::capture_tint_sample`] with these inputs would leave
    /// what the draw reads as it is. The draw reads the sample's frame only
    /// under an Iron Curtain or an airstrike mark (`presentation::lighting`,
    /// `effect_light`), so a sample without either that agrees on the rest
    /// is current whatever frame it holds.
    pub fn tint_sample_is_current(
        &self,
        flashed: bool,
        invulnerability: Option<&InvulnerabilityState>,
        airstrike: &crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
        airstrike_active: bool,
    ) -> bool {
        invulnerability.is_none()
            && !airstrike_active
            && self.tint_sample.as_ref().is_some_and(|sample| {
                sample.flashed == flashed
                    && sample.invulnerability.is_none()
                    && !sample.airstrike_active
                    && sample.airstrike == *airstrike
            })
    }

    pub fn tint_sample(&self) -> Option<&BuildingTintSample> {
        self.tint_sample.as_ref()
    }

    /// Building+6E6.
    pub fn damage_state_active(&self) -> bool {
        self.damage_state_active
    }

    /// Building+55C's slots.
    pub fn anim_slots(&self) -> &[Option<u64>; BUILDING_ANIM_SLOTS] {
        &self.anim_slots
    }

    /// Building+5B0's replay marks.
    pub fn anim_effect_replay(&self) -> &[bool; BUILDING_ANIM_SLOTS] {
        &self.anim_effect_replay
    }

    /// The StorageClass art.
    pub fn storage(&self) -> &BuildingStorage {
        &self.storage
    }

    /// Building+6EA.
    pub fn stuff_enabled(&self) -> bool {
        self.stuff_enabled
    }

    /// Building+6E4: OnConstructionComplete has run.
    pub fn actually_placed(&self) -> bool {
        self.actually_placed
    }

    /// Ares 3.0 BuildingClass_Place_SkipFreeUnits (10036860, hook 0x446AAF):
    /// whether this Place runs the free-unit block, which only the first
    /// Place to reach it does.
    pub fn take_free_units(&mut self) -> bool {
        !std::mem::replace(&mut self.free_units_done, true)
    }

    /// Whether a Place has reached the free-unit block (hashed).
    pub fn free_units_done(&self) -> bool {
        self.free_units_done
    }

    /// Ares ChronoWarpStateMachine::Update (`10070230`) drops +6E4 when it
    /// removes a chronoshifted building, so its next Place opens it again.
    pub fn clear_actually_placed(&mut self) {
        self.actually_placed = false;
    }

    /// Retained flag transition itself, shared by every reached caller.
    /// Returns whether native451EE0 proceeds to its ordered occupied-slot
    /// replacement loop.
    pub fn set_damage_state(&mut self, damaged: bool) -> bool {
        if self.damage_state_active == damaged {
            return false;
        }
        self.damage_state_active = damaged;
        true
    }

    /// Phobos `BuildingClass_Mission_Attack_TurretAnim` hook: begin the
    /// firing block before the native FireAt call. The caller has already
    /// established the slot-9 animation and HasTurret; this method applies
    /// the current power state's frame count. Returns whether it started a
    /// new block, for tests.
    pub fn begin_turret_anim_firing(&mut self, low_power: bool, object: &ObjectType) -> bool {
        let frames = if low_power {
            object.turret_anim_low_power_firing_frames
        } else {
            object.turret_anim_firing_frames
        };
        self.turret_anim.begin_firing(frames)
    }
}

/// Fixture setup for tests outside `building_art`.
#[cfg(any(test, feature = "test-support"))]
impl BuildingArt {
    /// A fixture's handle on the turret animation.
    pub fn turret_anim_mut_for_test(&mut self) -> &mut TurretAnimState {
        &mut self.turret_anim
    }

    pub fn set_actually_placed_for_test(&mut self, placed: bool) {
        self.actually_placed = placed;
    }

    pub fn set_damage_state_active_for_test(&mut self, active: bool) {
        self.damage_state_active = active;
    }

    pub fn set_stuff_enabled_for_test(&mut self, enabled: bool) {
        self.stuff_enabled = enabled;
    }

    pub fn anim_slots_mut_for_test(&mut self) -> &mut [Option<u64>; BUILDING_ANIM_SLOTS] {
        &mut self.anim_slots
    }

    pub fn set_turret_anim_draw_frame_for_test(&mut self, frame: Option<i32>) {
        self.turret_anim_draw_frame = frame;
    }

    pub fn anim_effect_replay_mut_for_test(&mut self) -> &mut [bool; BUILDING_ANIM_SLOTS] {
        &mut self.anim_effect_replay
    }

    pub fn storage_mut_for_test(&mut self) -> &mut BuildingStorage {
        &mut self.storage
    }
}

impl Default for BuildingArt {
    fn default() -> Self {
        Self {
            wall_tower_variant: -1,
            damage_state_active: false,
            anim_slots: [None; BUILDING_ANIM_SLOTS],
            anim_effect_replay: [false; BUILDING_ANIM_SLOTS],
            storage: BuildingStorage::default(),
            stuff_enabled: true,
            actually_placed: false,
            factory_unload_roof: None,
            turret_anim: TurretAnimState::default(),
            turret_anim_draw_frame: None,
            free_units_done: false,
            tint_sample: None,
        }
    }
}

/// An object that is not a Building never writes its art, and keeps none
/// (`GameEntity::building_art`).
impl crate::util::sparse::SparseDefault for BuildingArt {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingArt> =
            std::sync::LazyLock::new(BuildingArt::default);
        &DEFAULT
    }
}

/// Four retained Techno StorageClass float slots and Building's last refinery
/// tier+6F0. Building load reads the raw body; placement construction preserves
/// this owner. Ordinary construction6C95E0/43B9AF starts with all zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingStorage {
    amounts: [NativeF32Bits; 4],
    refinery_tier: i32,
}

impl BuildingStorage {
    /// The last refinery tier the art showed (`+0x6F0`).
    pub fn refinery_tier(self) -> i32 {
        self.refinery_tier
    }

    /// The same storage holding `amounts`: the view the art takes of a store
    /// its House holds in game (`building_art_storage::storage_view`).
    pub fn with_amounts(self, amounts: [NativeF32Bits; 4]) -> Self {
        Self { amounts, ..self }
    }

    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_amounts_for_test(&mut self, amounts: [NativeF32Bits; 4]) {
        self.amounts = amounts;
    }

    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_refinery_tier_for_test(&mut self, refinery_tier: i32) {
        self.refinery_tier = refinery_tier;
    }
}

impl Default for BuildingStorage {
    fn default() -> Self {
        Self {
            amounts: [NativeF32Bits::POSITIVE_ZERO; 4],
            refinery_tier: 0,
        }
    }
}

impl BuildingStorage {
    /// `StorageClass::GetAmount` / `GetTotalAmount` as Phobos DigitalDisplay
    /// reads it (`Ext/Techno/Body.Visuals.cpp:580-588`): one slot's integer
    /// amount, or the total when `slot` is `None`.
    pub fn display_amount(self, slot: Option<usize>) -> i32 {
        match slot {
            Some(slot) if slot < crate::sim::ares_tiberium_storage_state::STORAGE_SLOTS => {
                X87::ftol_i32_low_masked(X87::load_f32(self.amounts[slot]))
            }
            Some(_) => 0,
            None => self.total(),
        }
    }
    /// `StorageClass::GetTotalAmount @ 0x006C9650` of these four slots, through
    /// its one port (`TiberiumStore::total_amount`).
    pub fn total(self) -> i32 {
        TiberiumStore::from_amounts(self.amounts).total_amount()
    }
    /// gamemd's IDIV (445FE4, 450DAA, 450E12) traps on `Storage=0` under a
    /// stored total (and on MIN/-1); VERA carries on with the empty tier.
    pub fn tier(self, capacity: i32) -> i32 {
        let total = self.total();
        if total == 0 {
            return 0;
        }
        total.wrapping_shl(2).checked_div(capacity).unwrap_or(0)
    }
    pub fn silo_frame(self, capacity: i32) -> i32 {
        if capacity <= 0 {
            return 0;
        }
        let numerator = self.total().wrapping_shl(2);
        X87::ftol_i32_low_masked(X87::add(
            X87::div(X87::load_i32(numerator), X87::load_i32(capacity)),
            X87::load_f64(NativeF64Bits::HALF),
        ))
        .clamp(0, 3)
    }
}

impl BuildingArt {
    /// The store leaves the building for its House at Added_To_Game
    /// (`sim::ares_tiberium_storage`, while the money takes its Ares form).
    pub fn take_storage_amounts(&mut self) -> [NativeF32Bits; 4] {
        std::mem::replace(&mut self.storage.amounts, [NativeF32Bits::POSITIVE_ZERO; 4])
    }

    /// The store comes back from its House at Removed_From_Game.
    pub fn restore_storage_amounts(&mut self, amounts: [NativeF32Bits; 4]) {
        self.storage.amounts = amounts;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingStorage {
    /// A fixture's storage.
    pub fn from_raw_for_test(amounts: [NativeF32Bits; 4], refinery_tier: i32) -> Self {
        Self {
            amounts,
            refinery_tier,
        }
    }
}

/// Every frame [`firestorm_body_frame`] can answer for `object` beyond the
/// ordinary ones, for a consumer that must hold an image before DrawBody
/// asks for it: an Ares `Firestorm.Wall` section's connection frames. A
/// stock `FirestormWall=` type keeps frame 0.
pub fn firestorm_body_frames(object: &ObjectType, rules: &RuleSet) -> impl Iterator<Item = u16> {
    rules
        .ares_form()
        .then(|| crate::sim::ares_firestorm_state::firewall_body_frames(object))
        .flatten()
        .into_iter()
        .flatten()
}
