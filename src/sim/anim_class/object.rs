//! The animation instance: `AnimObject` with its runtime, draw and display
//! state, and the owner-relative coordinates and display sort keys derived
//! from it.

use super::firing_anim::FiringAnimTracking;
use super::{AnimId, AnimWorldCoord, flaming_guy};
use crate::sim::bounce::BounceState;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::NativeF64Bits;
use serde::{Deserialize, Serialize};

fn phobos_default_firepower_mult() -> NativeF64Bits {
    NativeF64Bits::ONE
}

pub use vera20k_sim_world::sim::anim_class::runtime_state::{
    AnimDisplayState, AnimDrawRuntime, AnimRemap, AnimRuntime,
};

/// Both slot lists own their animations exclusively. The attachment to a
/// moving object and the building draw flag have separate lifetimes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BuildingLink {
    Art(u64, u8),
    DamageFire(u64, u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnimObject {
    pub(super) stable_id: AnimId,
    pub(super) native_unique_id: i32,
    pub(crate) type_id: InternedId,
    /// World leptons — but **owner-relative whenever `owner_entity` is set**,
    /// exactly as `AnimClass::SetOwnerObject @ 0x00424B50` stores it. Read it
    /// through [`Simulation::anim_absolute_coord`] for a world position; read
    /// the field directly only where native reads the stored `ObjectClass`
    /// coordinate directly: the multiplayer sync checksum
    /// (`Compute_Game_Sync_Checksum @ 0x0064DAB0` folds `+0x9c`/`+0xa0`),
    /// HideIfNoOre and post-load Tiberium conversion4261D0. All three axes
    /// are world leptons.
    pub(super) world_coord: AnimWorldCoord,
    pub(super) draw_flags: u32,
    pub(super) z_adjust: i32,
    /// Optional ConvertClass palette selected by a producer after construction
    /// (for example OverlayClass CellAnim over a Tiberium cell).
    #[serde(default)]
    pub(super) remap: Option<AnimRemap>,
    pub(super) effective_end: i32,
    pub(super) effective_loop_end: i32,
    pub(super) runtime: AnimRuntime,
    pub(super) draw_runtime: AnimDrawRuntime,
    /// Per-viewer snapshots of native Anim+19D, for a producer whose byte
    /// depends on the native client's PlayerPtr. Every ordinary hidden-byte
    /// writer replaces this with a uniform value.
    #[serde(default)]
    pub(super) viewer_hidden: Option<AnimViewerHidden>,
    /// AnimClass `+0x196`: use the containing CellClass draw/palette authority.
    #[serde(default)]
    pub(super) use_cell_drawer: bool,
    /// AnimClass `+0x197`: created from a terrain tile animation descriptor.
    #[serde(default)]
    pub(super) terrain_attached: bool,
    /// Anim+198. Constructor421FF1 clears it; TAction416E2368 sets it
    /// only after constructor-time Start. Start424CF1/424D5F, AI423AC6
    /// and UnInit4255DA suppress effects, independently of drawing/Middle.
    #[serde(default)]
    pub(super) no_effects: bool,
    /// Anim+188. Normal ctor421FA4/421FC8 seeds1; default ctor4227FD/
    ///42280F and Next424877/424885 seed0. Load425280 retains saved bytes.
    /// Binary64 keeps the reader's fractional precision and full accumulator
    /// range, including a NoEffects backlog, beyond SimFixed's16.16 range.
    /// Basic IEEE operations are deterministic; NaN stores are canonicalized.
    /// https://doc.rust-lang.org/std/primitive.f64.html
    /// Precision residual: round-to-nearest replaces native PC53/chop. Near
    /// an integer threshold a long-running fire can emit on a different visit.
    pub(super) damage_accumulator: NativeF64Bits,
    pub(super) owner_entity: Option<u64>,
    /// Rebuilt from the building's saved slots. Damage fires remain linked
    /// after their owner expires until the animation itself is retired.
    #[serde(skip)]
    pub(super) building_link: Option<BuildingLink>,
    /// Anim+118: ctor421F44 clears it; Building45199B sets it. It suppresses
    /// independent drawing and admits451B40, even after the slot is cleared.
    #[serde(default)]
    pub(super) building_anim: bool,
    /// Phobos `AnimExt::Invoker` (`Ext/Anim/Body.h:28`): the Techno whose
    /// `SetInvoker` named this anim.
    #[serde(default)]
    pub(super) invoker: Option<u64>,
    /// Phobos `AnimExt::InvokerHouse` (`Ext/Anim/Body.h:29`).
    #[serde(default)]
    pub(super) invoker_house: Option<InternedId>,
    /// Phobos `AnimExt::FirepowerMult` (`Ext/Anim/Body.h:41`, default 1.0):
    /// cached invoker firepower multiplier for Phobos animation damage.
    #[serde(default = "phobos_default_firepower_mult")]
    pub(super) phobos_firepower_mult: NativeF64Bits,
    /// Phobos `AttachedAnimPosition` in effect for this attached instance.
    /// Derived from the current type at attach/type change; `Ground` makes
    /// `GetCoords` pin Z to the cell floor height.
    #[serde(default)]
    pub(super) phobos_attached_position: crate::rules::art_data::AttachedAnimPosition,
    /// Phobos `AnimExt::FromDeathUnit` (`Ext/Anim/Body.h:26`): the anim came
    /// from `AnimTypeExt::ProcessDestroyAnims` (`Ext/AnimType/Body.cpp:55`).
    #[serde(default)]
    pub(super) from_death_unit: bool,
    /// Phobos `AnimExt::DeathUnitFacing` (`Ext/Anim/Body.h:24`): the destroyed unit's body direction.
    #[serde(default)]
    pub(super) death_unit_facing: Option<u8>,
    /// Phobos `AnimExt::DeathUnitHasTurret` (`Ext/Anim/Body.h:27`).
    #[serde(default)]
    pub(super) death_unit_has_turret: bool,
    /// Phobos `AnimExt::DeathUnitTurretFacing` (`Ext/Anim/Body.h:25`, `DirStruct`, 16-bit raw).
    #[serde(default)]
    pub(super) death_unit_turret_facing: Option<u16>,
    /// Phobos `AnimExt` firing-anim tracking (`Ext/Anim/Body.h:36-40`): set
    /// by the `0x006FF42B` muzzle-anim hook when the firing weapon's
    /// `Anim.Update=` resolves on. Absent unless tracked.
    #[serde(default)]
    pub(super) firing_anim: Option<FiringAnimTracking>,
    /// Transient: `TechnoExt::IsDetachingForCloak` skips `AnimClass::Detach`
    /// for a type whose Phobos `DetachOnCloak=no`. Set only around the two
    /// cloak `Detach_All(false)` calls and cleared afterwards.
    #[serde(skip)]
    pub(crate) cloak_detach_exempt: bool,
    /// Phobos `AnimExt::AttachedSystem` (`Ext/Anim/Body.h`): the particle
    /// system created from `AttachedSystem=` for this animation.
    #[serde(default)]
    pub(super) attached_system: Option<u64>,
    /// Phobos `AnimExt::IsTechnoTrailerAnim` (`Ext/Anim/Body.h:32`): an
    /// aircraft trailer whose visibility falls back to its invoker when the
    /// animation has no owner object.
    #[serde(default)]
    pub(super) is_techno_trailer_anim: bool,
    /// Anim+179: constructor421FB0 clears it; normal AI completion424B31
    /// sets it before UnInit. Building451B40 distinguishes a completed
    /// retraction from an animation removed for another reason.
    #[serde(default)]
    pub(super) completed: bool,
    pub(super) start_sound_active: bool,
    pub(super) stop_sound_id: Option<InternedId>,
    pub(super) display: AnimDisplayState,
    /// `AnimClass+0x128`: a `Bouncer=` or `IsMeteor=` chunk's BounceClass
    /// body, both built by [`anim_constructor_draws`]. Its presence is `+0x194`.
    #[serde(default)]
    pub(super) bounce: Option<BounceState>,
    /// Anim+108/+114/+19A and Object falling words for IsFlamingGuy AI.
    #[serde(default)]
    pub(super) flaming_guy: Option<flaming_guy::FlamingGuyState>,
    /// `AnimClass+0x180`, the owning House (`SetOwnerHouse @ 0x00424CA0`).
    /// Its expiry also ends the anim (`0x004251D5`). The PsiWarning
    /// visibility test reads it against the local player (`0x0043B4C0`).
    #[serde(default)]
    pub(super) owner_house: Option<InternedId>,
    /// `AnimClass+0x17C`, the bullet whose expiry ends this anim
    /// (`0x00424C90` stores it; `AnimClass::PointerExpired @ 0x00425150`
    /// clears it and UnInits the anim). The nuclear missile's warning marker
    /// rides its missile this way.
    #[serde(default)]
    pub(super) attached_bullet: Option<u64>,
    /// `AnimClass+0xCC` when it names a `TerrainClass`: a tree's fire, which
    /// only the Ares terrain fire attaches (`sim::terrain_fire`). VERA keeps
    /// a terrain owner apart from `owner_entity` and its stored coordinate
    /// absolute: a terrain object never moves, so native's owner-relative
    /// form adds the same constant back on every read.
    #[serde(default)]
    pub(super) owner_terrain: Option<u64>,
    /// Kratos `Anim.X.Visibility=`: relation bitmask (`OWNER=1`, `ALLIES=2`,
    /// `ENEMIES=4`); `0`/`7` means every viewer can see the anim.
    #[serde(default)]
    pub(super) kratos_visibility: u8,
    /// Kratos `AnimStatus`: the anim damage cooldown timer
    /// (`_damageDelayTimer`) and whether its one-time initial start happened.
    #[serde(default)]
    pub(super) kratos_damage_timer: CdTimer,
    #[serde(default)]
    pub(super) kratos_damage_timer_started: bool,
    /// Kratos `AnimStatus::pCreater` and `_createrIsDeadth`.
    #[serde(default)]
    pub(super) kratos_creator: Option<u64>,
    #[serde(default)]
    pub(super) kratos_creator_dead: bool,
    /// VERA-only: `Some` for a presentation anim
    /// ([`AnimConstructorInput::Presentation`]), holding the layer it draws in
    /// while revealed, where an ordinary anim would hold a Display slot. A
    /// presentation anim is local, so it is never saved, compared or hashed.
    #[serde(skip)]
    pub(super) presentation: Option<Option<crate::sim::world::display_layers::DisplayLayer>>,
    /// VERA-only: a presentation anim's place in Display submission order,
    /// taken when it was last placed in its layer
    /// (`DisplayLayers::unshared_order`), where an ordinary anim's slot
    /// would hold it.
    #[serde(skip)]
    pub(super) presentation_order: u64,
    /// Set when a presentation animation attaches to an already-dead owner so
    /// its first local tick still runs the orphan check.
    #[serde(skip)]
    pub(super) owner_dead_on_attach: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct AnimViewerHidden {
    pub(super) viewers: Vec<(InternedId, bool)>,
    pub(super) other_hidden: bool,
}

impl AnimObject {
    /// Whether this is a presentation anim ([`AnimConstructorInput::Presentation`]).
    pub fn is_presentation(&self) -> bool {
        self.presentation.is_some()
    }

    /// The layer a revealed presentation anim draws in; `None` for an
    /// ordinary anim, which Display places, or a concealed one.
    pub fn presentation_layer(&self) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        self.presentation.flatten()
    }

    /// A presentation anim's place in Display submission order
    /// (`Simulation::picture_draw_order`).
    pub fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    /// Read the same hidden byte for a particular client without making
    /// simulation state depend on which house this process is displaying.
    pub fn hidden_for(&self, viewer: Option<InternedId>) -> bool {
        if let Some(snapshot) = &self.viewer_hidden {
            return viewer
                .and_then(|viewer| snapshot.viewers.iter().find(|(id, _)| *id == viewer))
                .map_or(snapshot.other_hidden, |(_, hidden)| *hidden);
        }
        self.draw_runtime.hidden
    }

    pub fn kratos_visibility(&self) -> u8 {
        self.kratos_visibility
    }

    pub(crate) fn set_kratos_style(&mut self, visibility: u8, translucent: bool) {
        self.kratos_visibility = visibility;
        self.draw_runtime.kratos_translucent = translucent;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn draw_runtime_mut_for_test(&mut self) -> &mut AnimDrawRuntime {
        &mut self.draw_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_slot_for_test(&mut self, value: Option<(u64, u8)>) {
        self.building_link = value.map(|(owner, slot)| BuildingLink::Art(owner, slot));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_start_sound_active_for_test(&mut self, value: bool) {
        self.start_sound_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_terrain_attached_for_test(&mut self, value: bool) {
        self.terrain_attached = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn runtime_mut_for_test(&mut self) -> &mut AnimRuntime {
        &mut self.runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn world_coord_mut_for_test(&mut self) -> &mut AnimWorldCoord {
        &mut self.world_coord
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn track_firing_anim_for_test(
        &mut self,
        weapon: InternedId,
        weapon_index: i32,
        burst_index: i32,
    ) {
        self.track_firing_anim(weapon, weapon_index, burst_index);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn firing_anim_state_for_test(&self) -> Option<(InternedId, i32, i32, u16, [i32; 3])> {
        self.firing_anim.map(|tracking| {
            (
                tracking.weapon,
                tracking.weapon_index,
                tracking.burst_index,
                tracking.last_facing,
                tracking.last_coords,
            )
        })
    }

    /// Building43F738 moves a slot anim to its building's new coordinate;
    /// it neither reconstructs the anim nor resets its timers.
    pub(crate) fn move_with_building(&mut self, coord: AnimWorldCoord) {
        self.world_coord = coord;
    }

    /// The anim takes slot `slot` of `building` (Building+55C), with the
    /// slot config's `ZAdjust=`. The reverse index is derived from that slot.
    pub(crate) fn enter_building_slot(&mut self, building: u64, slot: u8, z_adjust: i32) {
        self.building_link = Some(BuildingLink::Art(building, slot));
        self.z_adjust = z_adjust;
    }

    /// The building slot leaves the anim: the index is cleared and returned.
    pub(crate) fn take_building_slot(&mut self) -> Option<(u64, u8)> {
        let slot = self.building_slot()?;
        self.building_link = None;
        Some(slot)
    }

    pub(super) fn enter_damage_fire_slot(&mut self, building: u64, slot: u8) {
        self.building_link = Some(BuildingLink::DamageFire(building, slot));
    }

    pub(super) fn take_damage_fire_slot(&mut self) -> Option<(u64, u8)> {
        let slot = self.damage_fire_slot()?;
        self.building_link = None;
        Some(slot)
    }

    /// Anim pause (`0x00425260`): only Anim+19E changes; the absolute frame
    /// timer keeps running.
    pub(crate) fn pause(&mut self) {
        self.runtime.paused = true;
    }

    /// Anim resume (`0x00425270`).
    pub(crate) fn resume(&mut self) {
        self.runtime.paused = false;
    }

    /// A building's Temporal erase on one slot anim: `0x004521C0` freezes it
    /// (+11A) and draws it translucent (+119); `0x00452210` clears both.
    ///
    /// RESIDUAL: the erase also saves the frame (+11C) and the release sets
    /// +11B, which AI (`0x00423C03..0x00423C1D`) clears once the frame comes
    /// back round to the saved one. Nothing else reads either, so neither is
    /// kept.
    pub(crate) fn set_temporal_erase(&mut self, erased: bool) {
        self.runtime.temporal_paused = erased;
        self.draw_runtime.forced_translucent = erased;
    }

    /// `0x00451B25`: a slot anim created while its building is being erased
    /// starts frozen (+11A), but opaque.
    pub(crate) fn temporal_pause(&mut self) {
        self.runtime.temporal_paused = true;
    }

    /// Phobos `AttachedAnimFlag::Temporal` writes only `AnimClass+11A`
    /// (`UnderTemporal`), unlike a building slot's erase, which also makes the
    /// anim translucent; clearing it leaves +119 alone.
    pub(crate) fn pause_attach_effect_anim_for_temporal(&mut self) {
        self.runtime.temporal_paused = true;
    }

    /// The AttachEffect leaves temporal: clear +11A without touching +119.
    pub(crate) fn clear_attach_effect_anim_temporal(&mut self) {
        self.runtime.temporal_paused = false;
    }

    /// A building writes the anim's current frame: a slot successor keeps
    /// its predecessor's frame, and SiloDamage (`0x00450D81`) shows the
    /// storage tier.
    pub(crate) fn jump_to_frame(&mut self, frame: i32) {
        self.runtime.current_frame = frame;
    }

    /// A turret building aims its slot-9 anim (`0x004466C5..0x004466CB`,
    /// `0x00451286..0x0045128C`, `0x0044FE17..0x0044FE1D`): it writes the
    /// frame (`+0xAC`) and a zero frame step (`+0xC4`), so the stage timer
    /// keeps running without moving the frame.
    pub(crate) fn hold_at_frame(&mut self, frame: i32) {
        self.runtime.current_frame = frame;
        self.runtime.frame_step = 0;
    }

    /// Phobos `AnimExt::ChangeAnimType(..., resetLoops=false, restart=false)`:
    /// keep the percentage through the old `End`, install the new type and rate,
    /// zero `Accum`, and take the new type's direction. The remaining loops are
    /// kept.
    pub(crate) fn change_type_preserving_progress(
        &mut self,
        type_id: InternedId,
        effective_end: i32,
        effective_loop_end: i32,
        rate_reload: u16,
        frame_timer: CdTimer,
        reverse: bool,
        attached_position: crate::rules::art_data::AttachedAnimPosition,
    ) {
        let old_end = self.effective_end.max(1);
        let percent = f64::from(self.runtime.current_frame) / f64::from(old_end);
        self.type_id = type_id;
        self.effective_end = effective_end;
        self.effective_loop_end = effective_loop_end;
        self.runtime.current_frame = (f64::from(effective_end) * percent) as i32;
        self.runtime.frame_step = if reverse { -1 } else { 1 };
        self.runtime.constructor_reverse = reverse;
        self.runtime.rate_reload = rate_reload;
        self.runtime.frame_timer = frame_timer;
        self.phobos_attached_position = attached_position;
        self.damage_accumulator = NativeF64Bits::POSITIVE_ZERO;
    }

    /// Hold the current loop until the owning effect explicitly destroys it.
    /// Ares attached animation1005872F stores byte255 at Anim+195.
    pub(crate) fn hold_loops(&mut self) {
        self.runtime.loop_remaining = u8::MAX;
    }

    /// No loops remain: the anim ends after its current pass. The
    /// parachute release and the ChronoPlacement release use it.
    pub(crate) fn end_loops(&mut self) {
        self.runtime.loop_remaining = 0;
    }

    pub const fn stable_id(&self) -> AnimId {
        self.stable_id
    }

    pub const fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    pub const fn type_id(&self) -> InternedId {
        self.type_id
    }

    pub const fn world_coord(&self) -> AnimWorldCoord {
        self.world_coord
    }

    /// Recenter an attached animation onto a replacement object's world coordinate.
    pub(crate) fn recenter_at(&mut self, coord: AnimWorldCoord) {
        self.world_coord = coord;
    }

    pub const fn draw_flags(&self) -> u32 {
        self.draw_flags
    }

    pub const fn z_adjust(&self) -> i32 {
        self.z_adjust
    }

    pub const fn effective_end(&self) -> i32 {
        self.effective_end
    }

    pub const fn effective_loop_end(&self) -> i32 {
        self.effective_loop_end
    }

    pub const fn runtime(&self) -> &AnimRuntime {
        &self.runtime
    }

    pub const fn draw_runtime(&self) -> AnimDrawRuntime {
        self.draw_runtime
    }

    pub const fn use_cell_drawer(&self) -> bool {
        self.use_cell_drawer
    }

    pub const fn terrain_attached(&self) -> bool {
        self.terrain_attached
    }

    pub const fn owner_entity(&self) -> Option<u64> {
        self.owner_entity
    }

    pub const fn building_slot(&self) -> Option<(u64, u8)> {
        match self.building_link {
            Some(BuildingLink::Art(owner, slot)) => Some((owner, slot)),
            _ => None,
        }
    }

    pub const fn damage_fire_slot(&self) -> Option<(u64, u8)> {
        match self.building_link {
            Some(BuildingLink::DamageFire(owner, slot)) => Some((owner, slot)),
            _ => None,
        }
    }

    pub const fn start_sound_active(&self) -> bool {
        self.start_sound_active
    }

    pub const fn stop_sound_id(&self) -> Option<InternedId> {
        self.stop_sound_id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn display(&self) -> &AnimDisplayState {
        &self.display
    }

    pub const fn bounce(&self) -> Option<BounceState> {
        self.bounce
    }

    pub fn remap(&self) -> Option<AnimRemap> {
        self.remap
    }

    pub fn no_effects(&self) -> bool {
        self.no_effects
    }

    pub fn completed(&self) -> bool {
        self.completed
    }

    pub fn is_building_anim(&self) -> bool {
        self.building_anim
    }

    /// Building45199B..4519A2 marks the slot animation and replaces its
    /// constructor YSortAdjust with the building slot's retained value.
    /// The Anim store touch invalidates the existing Ground key cache.
    /// Native reader/store/sort evidence: building_slot_replacement.display.json.
    pub(crate) fn mark_building_anim(&mut self, y_sort: i32) {
        self.building_anim = true;
        self.display.y_sort_adjust = y_sort;
    }

    /// Ares `BuildingExt::ExtData::UpdateFirewall @ 10013280` stores its
    /// own anims in `building`'s `slot` and sets only Anim+0x118: the
    /// constructor's ZAdjust and YSortAdjust stay.
    pub(crate) fn enter_ares_firewall_slot(&mut self, building: u64, slot: u8) {
        self.building_anim = true;
        self.building_link = Some(BuildingLink::Art(building, slot));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_building_expiry_fixture(&mut self, marker: bool, completed: bool) {
        self.building_anim = marker;
        self.completed = completed;
    }

    /// Minimal unattached object for tests of storage, lifecycle and checksum
    /// consumers. Runtime producers use the animation constructor below.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_unattached_for_test(
        stable_id: AnimId,
        native_unique_id: i32,
        type_id: InternedId,
        world_coord: AnimWorldCoord,
        runtime: AnimRuntime,
    ) -> Self {
        Self {
            stable_id,
            native_unique_id,
            type_id,
            world_coord,
            draw_flags: 0,
            z_adjust: 0,
            remap: None,
            effective_end: 1,
            effective_loop_end: 1,
            runtime,
            draw_runtime: AnimDrawRuntime::default(),
            viewer_hidden: None,
            use_cell_drawer: false,
            terrain_attached: false,
            no_effects: false,
            damage_accumulator: NativeF64Bits::POSITIVE_ZERO,
            owner_entity: None,
            building_link: None,
            building_anim: false,
            invoker: None,
            invoker_house: None,
            phobos_firepower_mult: NativeF64Bits::ONE,
            phobos_attached_position: crate::rules::art_data::AttachedAnimPosition::Default,
            from_death_unit: false,
            death_unit_facing: None,
            death_unit_has_turret: false,
            death_unit_turret_facing: None,
            completed: false,
            firing_anim: None,
            cloak_detach_exempt: false,
            attached_system: None,
            is_techno_trailer_anim: false,
            start_sound_active: false,
            stop_sound_id: None,
            display: AnimDisplayState::default(),
            bounce: None,
            flaming_guy: None,
            owner_house: None,
            kratos_visibility: 0,
            attached_bullet: None,
            owner_terrain: None,
            kratos_damage_timer: CdTimer::default(),
            kratos_damage_timer_started: false,
            kratos_creator: None,
            kratos_creator_dead: false,
            presentation: None,
            presentation_order: 0,
            owner_dead_on_attach: false,
        }
    }

    /// Mark the fixture's anim as a presentation anim outside the Anim array.
    #[cfg(test)]
    pub(crate) fn mark_presentation_for_test(&mut self) {
        self.presentation = Some(None);
    }

    /// Supply the owner/invoker houses Phobos `AltPalette` selects between.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_phobos_palette_houses_for_test(
        &mut self,
        owner_house: Option<InternedId>,
        invoker_house: Option<InternedId>,
    ) {
        self.owner_house = owner_house;
        self.invoker_house = invoker_house;
    }

    /// The owning House (`AnimClass+0x180`); Phobos selects AltPalette colours
    /// from it, so the presentation lookup reads it in every build.
    pub fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    /// Phobos `AnimExt::Invoker` (`Ext/Anim/Body.h:28`).
    pub fn invoker(&self) -> Option<u64> {
        self.invoker
    }

    /// Phobos `AnimExt::InvokerHouse` (`Ext/Anim/Body.h:29`).
    pub fn invoker_house(&self) -> Option<InternedId> {
        self.invoker_house
    }

    /// Phobos `AnimExt::FromDeathUnit`: a destruction-animation receipt.
    pub fn from_death_unit(&self) -> bool {
        self.from_death_unit
    }

    /// Phobos `AnimExt::DeathUnitFacing`: the destroyed unit's body DirType.
    pub fn death_unit_facing(&self) -> Option<u8> {
        self.death_unit_facing
    }

    /// Phobos `AnimExt::DeathUnitHasTurret` (`Ext/Anim/Body.h:27`).
    pub fn death_unit_has_turret(&self) -> bool {
        self.death_unit_has_turret
    }

    /// Phobos `AnimExt::DeathUnitTurretFacing`: the turret's 16-bit direction.
    pub fn death_unit_turret_facing(&self) -> Option<u16> {
        self.death_unit_turret_facing
    }

    /// The bullet whose expiry ends this anim (`AnimClass+0x17C`).
    pub fn attached_bullet(&self) -> Option<u64> {
        self.attached_bullet
    }

    /// The ids `Simulation::anim_pointer_expired` compares: the owner object
    /// (`AnimClass+0xCC`), the attached bullet (`+0x17C`) and the attached
    /// particle system (`+0x108`). VERA-only: feeds the pointer-expiry listener
    /// index (`ExpiryListeners`); a field that callback compares must be named
    /// here too.
    pub(crate) fn expiry_names(&self) -> [Option<u64>; 3] {
        // An anim names at most one owner at `+0xCC`.
        let owner = self.owner_entity.or(self.owner_terrain);
        [owner, self.attached_bullet, self.attached_system]
    }

    /// Preserve the former field order; the new damage-fire reverse index is
    /// derived from already-hashed Building slots and never enters this fold.
    pub(crate) fn hash_state(&self, scheduled: bool, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.stable_id.hash(hasher);
        self.native_unique_id.hash(hasher);
        self.type_id.hash(hasher);
        self.world_coord.hash(hasher);
        self.draw_flags.hash(hasher);
        self.z_adjust.hash(hasher);
        self.remap.hash(hasher);
        self.effective_end.hash(hasher);
        self.effective_loop_end.hash(hasher);
        self.runtime.hash(hasher);
        self.draw_runtime.hash(hasher);
        if let Some(snapshot) = &self.viewer_hidden {
            "AnimViewerHidden".hash(hasher);
            snapshot.hash(hasher);
        }
        self.use_cell_drawer.hash(hasher);
        self.terrain_attached.hash(hasher);
        scheduled.hash(hasher);
        self.owner_entity.hash(hasher);
        self.building_slot().hash(hasher);
        self.start_sound_active.hash(hasher);
        self.stop_sound_id.hash(hasher);
        self.completed.hash(hasher);
        self.building_anim.hash(hasher);
        // The retained native byte affects later Start/UnInit behavior.
        // False preserves pre-existing hashes and compatibility fixtures.
        if self.no_effects {
            b"anim-no-effects-v1".hash(hasher);
            self.no_effects.hash(hasher);
        }
        if self.damage_accumulator != NativeF64Bits::ONE {
            b"anim-damage-accumulator-v1".hash(hasher);
            self.damage_accumulator.hash(hasher);
        }
        // Unset links add no bytes, preserving earlier streams.
        if self.owner_house.is_some() || self.attached_bullet.is_some() {
            b"anim-owner-house-bullet-v1".hash(hasher);
            self.owner_house.hash(hasher);
            self.attached_bullet.hash(hasher);
        }
        if self.kratos_damage_timer_started
            || self.kratos_creator.is_some()
            || self.kratos_creator_dead
        {
            b"kratos-anim-damage-state-v1".hash(hasher);
            self.kratos_damage_timer.hash(hasher);
            self.kratos_damage_timer_started.hash(hasher);
            self.kratos_creator.hash(hasher);
            self.kratos_creator_dead.hash(hasher);
        }
        if self.invoker.is_some() || self.invoker_house.is_some() {
            b"anim-invoker-v1".hash(hasher);
            self.invoker.hash(hasher);
            self.invoker_house.hash(hasher);
        }
        if self.phobos_firepower_mult != NativeF64Bits::ONE {
            b"phobos-anim-firepower-mult-v1".hash(hasher);
            self.phobos_firepower_mult.hash(hasher);
        }
        if self.from_death_unit
            || self.death_unit_facing.is_some()
            || self.death_unit_has_turret
            || self.death_unit_turret_facing.is_some()
        {
            b"anim-death-unit-v1".hash(hasher);
            self.from_death_unit.hash(hasher);
            self.death_unit_facing.hash(hasher);
            self.death_unit_has_turret.hash(hasher);
            self.death_unit_turret_facing.hash(hasher);
        }
        if let Some(state) = &self.flaming_guy {
            b"anim-flaming-guy-v1".hash(hasher);
            state.hash(hasher);
        }
        if let Some(terrain) = self.owner_terrain {
            b"anim-owner-terrain-v1".hash(hasher);
            terrain.hash(hasher);
        }
        // Untracked anims add no bytes, preserving earlier streams.
        if let Some(tracking) = &self.firing_anim {
            b"anim-firing-anim-v1".hash(hasher);
            tracking.hash(hasher);
        }
        if let Some(system) = self.attached_system {
            b"anim-attached-system-v1".hash(hasher);
            system.hash(hasher);
        }
        if self.is_techno_trailer_anim {
            b"anim-techno-trailer-v1".hash(hasher);
            self.is_techno_trailer_anim.hash(hasher);
        }
        self.display.hash(hasher);
    }
}

/// Phobos `AnimClass_DrawIt_Visibility` (hook `0x00423061`,
/// `Ext/Anim/Hooks.cpp:524..570`). Presentation asks once per viewer; the
/// function reads the anim's type ART keys (`VisibleTo`,
/// `VisibleTo.ConsiderInvokerAsOwner`, `RestrictVisibilityIfCloaked`) and the
/// owning Techno's live cloak/sensor state.
pub fn anim_phobos_visible_to(
    anim: &AnimObject,
    viewer: Option<InternedId>,
    viewer_is_observer: bool,
    rules: &crate::rules::ruleset::RuleSet,
    entities: &crate::sim::entity_store::EntityStore,
    houses: &crate::sim::houses::Houses,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
    fog: &crate::sim::vision::FogState,
    attached_entity_id: Option<u64>,
) -> bool {
    use crate::rules::phobos_shields::AffectedHouse;
    if !rules.phobos() {
        return true;
    }
    let type_name = interner.resolve(anim.type_id);
    let Some(config) = rules.art().anim_runtime_config(type_name) else {
        return true;
    };
    if !config.phobos_restrict_visibility_if_cloaked
        && config.phobos_visible_to == AffectedHouse::ALL
    {
        return true;
    }
    let mut techno = attached_entity_id
        .or(anim.owner_entity)
        .and_then(|id| entities.get(id));
    if techno.is_none() && anim.is_techno_trailer_anim {
        techno = anim.invoker.and_then(|id| entities.get(id));
    }
    if config.phobos_restrict_visibility_if_cloaked
        && !viewer_is_observer
        && let (Some(viewer), Some(techno)) = (viewer, techno)
        && entities
            .cloak(techno.stable_id())
            .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
    {
        let allied = alliances.is_allied(interner, techno.owner(), viewer);
        let sensor = fog.has_sensor_for_house(viewer, techno.position.rx(), techno.position.ry());
        if !allied && !sensor {
            return false;
        }
    }
    let mut owner = techno
        .map(crate::sim::game_entity::GameEntity::owner)
        .or(anim.owner_house);
    if config.phobos_visible_to_consider_invoker_as_owner {
        if let Some(invoker) = anim
            .invoker
            .and_then(|id| entities.get(id))
            .map(crate::sim::game_entity::GameEntity::owner)
        {
            owner = Some(invoker);
        } else if let Some(invoker_house) = anim.invoker_house {
            owner = Some(invoker_house);
        }
    }
    if viewer_is_observer {
        return true;
    }
    let Some(viewer) = viewer else {
        return true;
    };
    // `EnumFunctions::CanTargetHouse(AffectedHouse::All, ...)` returns true
    // before reading either house, so an unowned anim (no attached Techno and
    // no owner House) stays visible to every viewer for the default selector.
    if config.phobos_visible_to == AffectedHouse::ALL {
        return true;
    }
    let Some(owner) = owner else {
        return false;
    };
    crate::sim::combat::can_target_house(
        config.phobos_visible_to,
        owner,
        viewer,
        houses,
        alliances,
        interner,
    )
}

/// Kratos `AnimationEffect` `Visibility`: relation bitmask against the local
/// viewer (`OWNER=1`, `ALLIES=2`, `ENEMIES=4`). An empty mask or an anim
/// without an owning house stays visible everywhere.
pub fn anim_kratos_visible_to(
    anim: &AnimObject,
    viewer: Option<InternedId>,
    interner: &crate::sim::intern::StringInterner,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
) -> bool {
    let mask = anim.kratos_visibility;
    if mask == 0 || mask == 7 {
        return true;
    }
    let (Some(owner), Some(viewer)) = (anim.owner_house, viewer) else {
        return true;
    };
    let relation = if owner == viewer {
        1
    } else if alliances.is_allied(interner, owner, viewer) {
        2
    } else {
        4
    };
    mask & relation != 0
}

/// The owner centre (its GetCoords) an attached anim's stored coordinate is
/// relative to.
pub(super) fn anim_owner_world_coords(
    owner: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> AnimWorldCoord {
    let centre = crate::sim::movement::ground_pose::object_get_coords(owner, on_bridge, terrain);
    AnimWorldCoord {
        x: centre.x,
        y: centre.y,
        z: centre.z,
    }
}

/// Anim GetYSort (422BC0 -> Object5F6BD0 -> GetCoords422BE0, plus the
/// retained instance+104): the absolute X + Y plus the adjust. An attached
/// anim stores an owner-relative coordinate, so its key is
/// [`anim_own_sort_term`] plus [`anim_owner_sort_term`] (wrapping, so the
/// terms add in any order).
pub(crate) fn anim_display_sort_key(
    anim: &AnimObject,
    entities: &crate::sim::entity_store::EntityStore,
) -> i32 {
    let owner = anim.owner_entity.and_then(|id| entities.get(id));
    anim_own_sort_term(anim).wrapping_add(owner.map_or(0, anim_owner_sort_term))
}

/// The anim's own part of its GetYSort: the stored coordinate's X + Y plus
/// the retained adjust. Type changes do not recopy the adjust.
pub(crate) fn anim_own_sort_term(anim: &AnimObject) -> i32 {
    anim.world_coord
        .x
        .wrapping_add(anim.world_coord.y)
        .wrapping_add(anim.display.y_sort_adjust())
}

/// What an attached anim's GetYSort adds for its owner: the X + Y of the
/// owner's centre ([`anim_owner_world_coords`], whose Z the key never reads).
pub(crate) fn anim_owner_sort_term(owner: &crate::sim::game_entity::GameEntity) -> i32 {
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(owner);
    x.wrapping_add(y)
}

/// `MapClass::GetCellFloorHeight @ 0x00578080` for Phobos's
/// `AttachedAnimPosition=ground` override in the virtual `GetCoords` hook.
/// `query_ground_height` rejects only unsupported slope data; fall back to Z=0
/// rather than panicking on malformed external terrain. With no terrain (a
/// headless fixture) there is no map cell, so the flat base height 0 applies.
pub(super) fn phobos_attached_ground_z(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> i32 {
    let Some(terrain) = terrain else {
        return 0;
    };
    crate::sim::movement::ground_pose::query_ground_height(
        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
        crate::sim::components::DriveCoord { x, y, z: 0 },
    )
    .unwrap_or(0)
}

pub(crate) fn anim_world_coords(
    anim: &AnimObject,
    entities: &crate::sim::entity_store::EntityStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> AnimWorldCoord {
    let mut coord = if let Some((owner, owner_status)) = anim
        .owner_entity
        .and_then(|id| entities.get_with_status(id))
    {
        let owner = anim_owner_world_coords(owner, owner_status.on_bridge(), terrain);
        AnimWorldCoord {
            x: anim.world_coord.x.wrapping_add(owner.x),
            y: anim.world_coord.y.wrapping_add(owner.y),
            z: anim.world_coord.z.wrapping_add(owner.z),
        }
    } else {
        anim.world_coord
    };
    // Phobos `_GetCenterCoords`: attached Ground animations pin Z to the
    // floor of their final XY on every GetCoords query.
    if anim.phobos_attached_position == crate::rules::art_data::AttachedAnimPosition::Ground
        && (anim.owner_entity.is_some() || anim.owner_terrain.is_some())
    {
        coord.z = phobos_attached_ground_z(terrain, coord.x, coord.y);
    }
    coord
}
