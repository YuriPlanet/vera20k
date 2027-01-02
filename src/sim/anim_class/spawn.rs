//! Making anims: the AnimClass constructor and its draws, the producers that
//! call it (effects, combat explosions, trigger, meteor and drop-zone anims,
//! bullet warnings, named follow-ups), cell occupancy and load-time tile anims.

use super::ai::{middle_frame, native_loop_remaining};
use super::bounce::{BOUNCER_GRAVITY, bouncer_launch};
use super::{
    AnimDisplayState, AnimId, AnimObject, AnimOccupationOperation, AnimRemap, AnimRuntime,
    AnimSpawnError, AnimWorldCoord, COMBAT_EXPLOSION_DRAW_FLAGS, COMBAT_EXPLOSION_Z_ADJUST,
    anim_world_coords, apply_anim_raw_occupation,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimFollowUp;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::ai::anim_start;
use crate::sim::anim_class::lifecycle::anim_owner_coords;
use crate::sim::anim_class::lifecycle::intern_presentation_chain;
use crate::sim::anim_class::lifecycle::scalar_delete_anim;
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::anim_class::store::effect_anims_presented;
use crate::sim::bounce::BounceState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::get_cellclass_in_query;
use crate::sim::combat::destruction_effects::apply_phobos_set_anim_owner_house_kind;
use crate::sim::combat::destruction_effects::ares_set_make_inf_owner;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::movement::ground_pose::deck_surface_z;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::{RawCellKey, infantry_raw_occupation_mask};
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::psychic_detection::psychic_detection_sites;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::fog_viewers;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::logic_objects::reveal_anim;
use crate::sim::world::represented_player_maps;
use crate::sim::world::reveal_area;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::trigger_cell_coord;
use crate::sim::world::trigger_waypoint_coord;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF64Bits, NativeX87Error};

impl Simulation {
    pub fn anim(&self, id: AnimId) -> Option<&AnimObject> {
        self.substrate.anims.get(id)
    }

    pub fn anims(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.substrate.anims.iter()
    }
}

/// An anim's stage (`AnimClass+0xAC`) and its image's frame count (the
/// type's GetImage, vt+0x9C, SHP header `+0x6`; 0 for an image that never
/// bound), or `None` once the anim has left the store. The superweapons
/// pace themselves by it: the Psychic Dominator's followed anim
/// (`PsyDom::Process @ 0x0053AF40`) and the Lightning Storm's clouds
/// (`LightningStorm::Process @ 0x0053A6C0`).
pub(crate) fn anim_stage_and_frames(
    anims: &AnimStore,
    interner: &StringInterner,
    id: AnimId,
    rules: &RuleSet,
) -> Option<(i32, i32)> {
    let anim = anims.get(id)?;
    let frames = interner
        .anim_type_config(anim.type_id, rules)
        .and_then(|config| config.raw_shp_frame_count)
        .unwrap_or(0);
    Some((anim.runtime.current_frame, frames))
}

impl Simulation {
    /// `AnimClass::MarkCellOccupancy` (vt+0xF0 = `0x00426270`) at the anim's
    /// stored Location, called directly: InfantryClass::ReceiveDamage's
    /// InfDeath 9 arm marks its new InfantryMutate anim (`0x00518B26`),
    /// whatever the anim's `MakeInfantry=`.
    pub(crate) fn anim_mark_cell_occupancy(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: AnimId,
    ) {
        if let Some(location) = substrate.anims.get(id).map(|anim| anim.world_coord) {
            Self::apply_make_infantry_raw_occupation(
                substrate,
                resolved_terrain,
                location,
                AnimOccupationOperation::Mark,
            );
        }
    }

    /// Phobos `CreateUnit=` occupation helpers pass
    /// `pThis->GetCell()->GetCoordsWithBridge()` to
    /// `MarkAllOccupationBits`/`UnmarkAllOccupationBits`: the containing cell's
    /// centre at its ground or bridge deck Z, not the animation's own Location.
    pub(super) fn create_unit_occupation_coords(
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        location: AnimWorldCoord,
    ) -> AnimWorldCoord {
        let Some(terrain) = resolved_terrain.as_ref() else {
            return AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: 0,
            };
        };
        let cells = NativeCellQuery::canonical(terrain);
        let identity = cells.lookup_world(location.x, location.y);
        let (rx, ry) = cells.coord(identity);
        let cell =
            get_cellclass_in_query(Some(terrain), i32::from(rx), i32::from(ry), Some(&cells));
        let at = cell.get_coords();
        let z = if cells.flags(identity) & 0x100 != 0 {
            deck_surface_z(&cells, identity, at.z)
        } else {
            at.z
        };
        AnimWorldCoord {
            x: at.x,
            y: at.y,
            z,
        }
    }

    /// `AnimClass::MarkCellOccupancy` (`0x00426270`) and `ClearCellOccupancy`
    /// (`0x00426300`) for a MakeInfantry anim at its raw Location: the sub-cell
    /// (`0x004810A0`), the cell through Map[coord] (`0x00565730`), whose miss
    /// is the shared dummy cell, and the floor there (`0x00578080`).
    pub(super) fn apply_make_infantry_raw_occupation(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        location: AnimWorldCoord,
        operation: AnimOccupationOperation,
    ) {
        let mask = infantry_raw_occupation_mask(
            SimFixed::from_num(location.x & 0xff),
            SimFixed::from_num(location.y & 0xff),
        );
        let (key, deck_z, live_structural_bridge) = match resolved_terrain.as_ref() {
            Some(terrain) => {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                let cell = cells.lookup_world(location.x, location.y);
                let point = crate::sim::components::DriveCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                };
                let ground_z =
                    crate::sim::movement::ground_pose::query_ground_height(&cells, point)
                        .unwrap_or(0);
                // The mark reads live Cell+140 bit100. A stamped side cell needs
                // no own overlay (constructor5FC380, bridge_constructor.json
                // cases8..11).
                let live_structural_bridge = cells.flags(cell) & 0x100 != 0;
                (
                    RawCellKey::from_native(terrain, cell),
                    crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, ground_z),
                    live_structural_bridge,
                )
            }
            None => {
                let Some((rx, ry)) = Self::map_coord_cell(resolved_terrain, location.x, location.y)
                else {
                    return;
                };
                (
                    RawCellKey::Real(rx, ry),
                    crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
                    false,
                )
            }
        };
        apply_anim_raw_occupation(
            &mut substrate.raw_cell_occupation,
            key,
            mask,
            location.z,
            deck_z,
            live_structural_bridge,
            operation,
        );
    }

    /// Construct the `AnimClass` a producer described by cell, sub-cell and
    /// height level.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_anim_object(
        &mut self,
        rules: &RuleSet,
        descriptor: AnimClassSpawnDescriptor,
    ) -> Result<AnimId, AnimSpawnError> {
        spawn_anim_object(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            descriptor,
        )
    }
}

/// Construct the `AnimClass` a producer described by cell, sub-cell and
/// height level.
#[cfg(any(test, feature = "test-support"))]
pub fn spawn_anim_object(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    descriptor: AnimClassSpawnDescriptor,
) -> Result<AnimId, AnimSpawnError> {
    let world_coord = AnimWorldCoord::from_cell_sub_z(
        descriptor.rx,
        descriptor.ry,
        descriptor.sub_x,
        descriptor.sub_y,
        descriptor.z,
    );
    spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        None,
    )
}

impl Simulation {
    /// [`Self::spawn_anim_object`] for a muzzle flash, impact or trailer: it
    /// takes [`Self::effect_anim_constructor`], so after
    /// [`Self::present_effect_anims`] a picture-only type is a presentation
    /// anim, as in a match.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_effect_anim_object(
        &mut self,
        rules: &RuleSet,
        descriptor: AnimClassSpawnDescriptor,
    ) -> Result<AnimId, AnimSpawnError> {
        spawn_effect_anim_object(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &self.effect_anims,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            descriptor,
            Some(&self.houses),
        )
    }
}

/// [`Self::spawn_anim_object`] for a muzzle flash, impact or trailer: it
/// takes [`Self::effect_anim_constructor`], so after
/// [`Self::present_effect_anims`] a picture-only type is a presentation
/// anim, as in a match.
#[cfg(any(test, feature = "test-support"))]
pub fn spawn_effect_anim_object(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    descriptor: AnimClassSpawnDescriptor,
    houses: Option<&Houses>,
) -> Result<AnimId, AnimSpawnError> {
    let world_coord = AnimWorldCoord::from_cell_sub_z(
        descriptor.rx,
        descriptor.ry,
        descriptor.sub_x,
        descriptor.sub_y,
        descriptor.z,
    );
    let constructor =
        effect_anim_constructor(&*interner, effect_anims, rules, descriptor.type_name);
    spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        constructor,
        houses,
    )
}

impl Simulation {
    /// Construct one combat explosion as a real `AnimClass` instance.
    ///
    /// gamemd-derived: the warhead's `AnimList=` pick reaches
    /// `AnimClass::AnimClass @ 0x00421EA0` from `BulletClass::DetonateAtCoord`
    /// at `0x00469C93` (and identically at `0x0046A2F6`) with the argument row
    /// `(type, &impactCoord, delay 0, loopCount 1, drawFlags 0x2600,
    /// zAdjust -15, reverse 0)`. Read as raw pushes over
    /// `0x00469C40..0x00469CA0`: `PUSH 0x0` (reverse) at `0x00469C65`, then the
    /// by-value `CoordStruct` the `RET 0xC` helper at `0x0048ACE0` consumes,
    /// then `PUSH EAX` (-15), `PUSH 0x2600`, `PUSH 0x1`, `PUSH 0x0`,
    /// `PUSH ECX` (coord), `PUSH EBX` (type).
    ///
    /// Because `delay` is zero, `AnimClass::AnimClass` calls `AnimClass::Start
    /// @ 0x00424CE0` before returning — that is where `Report=`/`StartSound=`
    /// is played, from the single `AnimTypeClass+0x2F8` slot. So an explosion's
    /// sound is a constructor-time effect, not a first-tick one.
    ///
    /// Returns `None` if the type or its required runtime bounds never bound
    /// (see `ArtRegistry::bind_anim_class_assets`). A missing SHP is a bound
    /// native null image: its zero-frame animation still constructs and runs
    /// Start/Middle effects, then retires through the existing AI lifecycle.
    ///
    /// The anim is constructed at the producer's exact impact Z (`world_z`);
    /// `z` is only the level byte of the descriptor.
    pub fn spawn_combat_explosion_anim(
        &mut self,
        rules: &RuleSet,
        type_name: InternedId,
        rx: u16,
        ry: u16,
        sub_x: crate::util::fixed_math::SimFixed,
        sub_y: crate::util::fixed_math::SimFixed,
        z: u8,
        world_z: i32,
    ) -> Option<AnimId> {
        spawn_combat_explosion_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &self.houses,
            &self.effect_anims,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            type_name,
            rx,
            ry,
            sub_x,
            sub_y,
            z,
            world_z,
        )
    }
}

/// Construct one combat explosion as a real `AnimClass` instance.
///
/// gamemd-derived: the warhead's `AnimList=` pick reaches
/// `AnimClass::AnimClass @ 0x00421EA0` from `BulletClass::DetonateAtCoord`
/// at `0x00469C93` (and identically at `0x0046A2F6`) with the argument row
/// `(type, &impactCoord, delay 0, loopCount 1, drawFlags 0x2600,
/// zAdjust -15, reverse 0)`. Read as raw pushes over
/// `0x00469C40..0x00469CA0`: `PUSH 0x0` (reverse) at `0x00469C65`, then the
/// by-value `CoordStruct` the `RET 0xC` helper at `0x0048ACE0` consumes,
/// then `PUSH EAX` (-15), `PUSH 0x2600`, `PUSH 0x1`, `PUSH 0x0`,
/// `PUSH ECX` (coord), `PUSH EBX` (type).
///
/// Because `delay` is zero, `AnimClass::AnimClass` calls `AnimClass::Start
/// @ 0x00424CE0` before returning — that is where `Report=`/`StartSound=`
/// is played, from the single `AnimTypeClass+0x2F8` slot. So an explosion's
/// sound is a constructor-time effect, not a first-tick one.
///
/// Returns `None` if the type or its required runtime bounds never bound
/// (see `ArtRegistry::bind_anim_class_assets`). A missing SHP is a bound
/// native null image: its zero-frame animation still constructs and runs
/// Start/Middle effects, then retires through the existing AI lifecycle.
///
/// The anim is constructed at the producer's exact impact Z (`world_z`);
/// `z` is only the level byte of the descriptor.
pub fn spawn_combat_explosion_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: InternedId,
    rx: u16,
    ry: u16,
    sub_x: crate::util::fixed_math::SimFixed,
    sub_y: crate::util::fixed_math::SimFixed,
    z: u8,
    world_z: i32,
) -> Option<AnimId> {
    spawn_combat_explosion_anim_with_z_adjust(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        type_name,
        rx,
        ry,
        sub_x,
        sub_y,
        z,
        world_z,
        COMBAT_EXPLOSION_Z_ADJUST,
        None,
        true,
    )
}

/// [`Self::spawn_combat_explosion_anim`] with the Phobos warhead
/// `AnimZAdjust` substituted for the stock combat row's -15 and the
/// tail's invoker House installed after construction. Unless the caller
/// `keeps` the anim, a picture-only type runs as a presentation anim
/// ([`Self::effect_anim_constructor`]); [`Self::spawn_combat_explosion_anim`]
/// returns an anim its callers may keep (the nuke and Ares' PreImpactAnim
/// await theirs), so it always makes an ordinary one.
pub(crate) fn spawn_combat_explosion_anim_with_z_adjust(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: InternedId,
    rx: u16,
    ry: u16,
    sub_x: crate::util::fixed_math::SimFixed,
    sub_y: crate::util::fixed_math::SimFixed,
    z: u8,
    world_z: i32,
    z_adjust: i32,
    owner_house: Option<InternedId>,
    keeps: bool,
) -> Option<AnimId> {
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: COMBAT_EXPLOSION_DRAW_FLAGS,
        z_adjust,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    let world_coord = AnimWorldCoord {
        z: world_z,
        ..AnimWorldCoord::from_cell_sub_z(rx, ry, sub_x, sub_y, z)
    };
    let constructor = if keeps {
        AnimConstructorInput::Runtime
    } else {
        effect_anim_constructor(&*interner, effect_anims, rules, type_name)
    };
    match spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        constructor,
        Some(houses),
    ) {
        Ok(id) => {
            if let Some(house) = owner_house {
                assign_combat_explosion_owner_house(
                    substrate, interner, houses, rules, type_name, id, house,
                );
            }
            Some(id)
        }
        Err(error) => {
            log::debug!(
                "combat explosion [{}] did not construct: {error}",
                interner.resolve(type_name)
            );
            None
        }
    }
}

/// Install the Phobos Bullet-tail animation owner after construction
/// (`AnimExt::SetAnimOwnerHouseKind`): store the owner House and update
/// LightConvert only for a `MakeInfantry=` type or a `CreateUnit=` type with
/// `CreateUnit.RemapAnim=`, and not for a defeated House.
pub(crate) fn assign_combat_explosion_owner_house(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    type_name: InternedId,
    id: AnimId,
    house: InternedId,
) {
    substrate.set_anim_owner_house(id, house);
    if rules.phobos() {
        let (make_infantry, create_unit) = {
            let name = interner.resolve(type_name);
            rules
                .art()
                .anim_runtime_config(name)
                .map_or((false, None), |config| {
                    (config.make_infantry > -1, config.phobos_create_unit)
                })
        };
        let remaps = make_infantry || create_unit.is_some_and(|(_, remap)| remap);
        let defeated = houses.get(&house).is_some_and(|state| state.is_defeated());
        if remaps && !defeated {
            substrate.anims.set_anim_house_remap(id, house);
        }
    }
}

/// The constructor a muzzle flash, an impact or a trailer of type
/// `type_id` takes: a presentation anim when the match runs them
/// ([`Self::present_effect_anims`]) and the type changes nothing but
/// its picture ([`crate::rules::art_data::ArtRegistry::anim_presentation_only`]),
/// else an ordinary one. Only producers that keep no hold on the anim ask.
pub(crate) fn effect_anim_constructor(
    interner: &StringInterner,
    effect_anims: &EffectAnims,
    rules: &RuleSet,
    type_id: InternedId,
) -> AnimConstructorInput {
    // The set of types that affect play is keyed by name: one probe with
    // the name uppercased on the stack, no allocation.
    if effect_anims_presented(effect_anims)
        && rules
            .art()
            .anim_presentation_only(interner.resolve(type_id))
    {
        AnimConstructorInput::Presentation
    } else {
        AnimConstructorInput::Runtime
    }
}

impl Simulation {
    pub fn spawn_anim_at_world(
        &mut self,
        rules: &RuleSet,
        descriptor: AnimClassSpawnDescriptor,
        world_coord: AnimWorldCoord,
    ) -> Result<AnimId, AnimSpawnError> {
        spawn_anim_at_world(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            descriptor,
            world_coord,
            Some(&self.houses),
        )
    }

    /// [`spawn_owned_anim`] on this world's owners.
    pub(crate) fn spawn_owned_anim(
        &mut self,
        rules: &RuleSet,
        type_name: InternedId,
        world_coord: AnimWorldCoord,
        delay: u16,
        draw_flags: u32,
        owner_house: InternedId,
        owner_object: Option<u64>,
        invoker: Option<u64>,
    ) -> Option<AnimId> {
        spawn_owned_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            &self.houses,
            type_name,
            world_coord,
            delay,
            draw_flags,
            Some(owner_house),
            owner_object,
            invoker,
        )
    }
}

/// `AnimExt::CreateRandomAnim`'s construction half: a new anim at
/// `world_coord` with the `AnimClass` constructor's `delay` and `flags`, and
/// `owner_house` installed through the same
/// `SetAnimOwnerHouseKind(..., false, true)` tail the combat producer
/// uses for `SetOwnerObject`. `invoker` is retained for the native call's
/// invoker house; this owner keeps the invoker House.
pub(crate) fn spawn_owned_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    houses: &Houses,
    type_name: InternedId,
    world_coord: AnimWorldCoord,
    delay: u16,
    draw_flags: u32,
    owner_house: Option<InternedId>,
    owner_object: Option<u64>,
    invoker: Option<u64>,
) -> Option<AnimId> {
    spawn_owned_anim_ext(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        Some(houses),
        type_name,
        world_coord,
        1,
        delay,
        draw_flags,
        owner_house,
        owner_object,
        invoker,
        owner_house,
    )
}

/// Phobos `GameCreate<AnimClass>` with an explicit `loopCount`, optional
/// `Owner` house (`SetAnimOwnerHouseKind(..., false, true)`) and a copied
/// `Invoker`/`InvokerHouse` pair.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_owned_anim_ext(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    houses: Option<&Houses>,
    type_name: InternedId,
    world_coord: AnimWorldCoord,
    loop_count: i32,
    delay: u16,
    draw_flags: u32,
    owner_house: Option<InternedId>,
    owner_object: Option<u64>,
    invoker: Option<u64>,
    invoker_house: Option<InternedId>,
) -> Option<AnimId> {
    let (rx, ry, sub_x, sub_y, z) = world_coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay,
        loop_count,
        draw_flags,
        owner: owner_object,
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    let id = spawn_anim_at_world_with_constructor_houses(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        AnimConstructorInput::Runtime,
        houses,
    )
    .ok()?;
    if rules.phobos() {
        // Phobos `GameCreate<AnimClass>` producers finish with
        // `SetAnimOwnerHouseKind(pAnim, owner_house, nullptr, false, true)`.
        if let Some(houses) = houses {
            apply_phobos_set_anim_owner_house_kind(
                &mut *substrate,
                &*interner,
                rng,
                houses,
                id,
                type_name,
                rules,
                owner_house,
            );
        } else if let Some(owner_house) = owner_house {
            // Constructor-time fire spawn has no house registry to resolve
            // `MakeInfantryOwner`/`CreateUnit.Owner` against.
            substrate.set_anim_owner_house(id, owner_house);
        }
    } else if let Some(owner_house) = owner_house {
        substrate.set_anim_owner_house(id, owner_house);
    }
    substrate.set_anim_invoker(id, invoker, invoker_house);
    Some(id)
}

/// `AnimExt::CreateRandomAnim`'s name/random half: only names with a
/// declared `[AnimTypes]` type take part in `RandomRanged(0, size - 1)`,
/// one Scenario draw, and none is drawn when no name qualifies. The
/// construction half is [`spawn_owned_anim`].
pub(crate) fn pick_random_anim_type(
    interner: &mut StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    names: &[String],
) -> Option<InternedId> {
    let anims = resolved_anim_names(rules, names);
    if anims.is_empty() {
        return None;
    }
    let pick = rng.next_range_i32_inclusive(0, anims.len() as i32 - 1) as usize;
    Some(interner.intern(anims.get(pick)?))
}

/// The name half every Phobos anim list shares: `ValueableVector<AnimTypeClass*>`
/// drops a name that has no `[AnimTypes]` entry while reading
/// (`detail::read<AnimTypeClass*>`), so later index picks — the
/// `CreateRandomAnim` draw above and `HandleDebrisImpact`'s
/// `SplashAnims.PickRandom` — count only the names that resolved, in authored
/// order.
pub(crate) fn resolved_anim_names<'a>(rules: &RuleSet, names: &'a [String]) -> Vec<&'a str> {
    names
        .iter()
        .map(String::as_str)
        .filter(|name| rules.has_anim_type(name))
        .collect()
}

/// Phobos `HandleDebrisImpact`/`VoxelAnim` water wake: a non-empty resolved
/// `WakeAnim=` list replaces `[General] Wake=` (one `CreateRandomAnim` draw
/// over the resolved names); a meteor plays no stock wake.
pub(crate) fn phobos_water_wake(
    interner: &mut StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    wake_anims: &[String],
    is_meteor: bool,
) -> Option<InternedId> {
    if let Some(picked) = pick_random_anim_type(interner, rng, rules, wake_anims) {
        return Some(picked);
    }
    if is_meteor {
        return None;
    }
    let wake = rules.general.wake.name.as_str();
    (!wake.is_empty()).then(|| interner.intern(wake))
}

/// Phobos `HandleDebrisImpact` water splash: a present `SplashAnims=` (even an
/// empty or all-unresolved list) replaces `[CombatDamage] SplashList=`;
/// `PickRandom` draws over the resolved list, otherwise a meteor takes its
/// last entry and anything else its first.
pub(crate) fn phobos_water_splash(
    interner: &mut StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    splash_anims: Option<&[String]>,
    pick_random: bool,
    is_meteor: bool,
) -> Option<InternedId> {
    let list: &[String] = splash_anims.unwrap_or(&rules.combat_damage.splash_list);
    let resolved = resolved_anim_names(rules, list);
    let index =
        crate::sim::voxel_anim::pick_anim_index(resolved.len(), pick_random, is_meteor, rng)?;
    resolved.get(index).map(|name| interner.intern(name))
}

pub fn spawn_anim_at_world(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    descriptor: AnimClassSpawnDescriptor,
    world_coord: AnimWorldCoord,
    houses: Option<&Houses>,
) -> Result<AnimId, AnimSpawnError> {
    spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        AnimConstructorInput::Runtime,
        houses,
    )
}

/// Original TAction41 PlayAnimAtWP6E2290, reached at6DECB0.
/// Resolve8B4154[+90], use the shared signed waypoint/Ground/bridge
/// query, then constructor421EA0 with delay0/loop1/flags600. Native
/// sets+198 after the constructor returns, so its first Start effects
/// remain admitted. Invalid Rust input safely fails instead of taking
/// the original unchecked pointer access; stock operands are valid.
///
/// Ares 3.0 ActionClass_PlayAnimAt 10025C20 (hook 0x6E232E) gives a
/// `MakeInfantry=` type SetMakeInfOwner with the action's House as
/// invoker, victim and killer.
pub(crate) fn trigger_play_anim_at_waypoint(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_type_index: i32,
    waypoint: i32,
    house: Option<InternedId>,
) -> bool {
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    trigger_play_anim_at_cell(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        houses,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anim_type_index,
        cell,
        house,
    )
}

/// [`Self::trigger_play_anim_at_waypoint`] after the waypoint's cell is
/// resolved; a Wasm module's `SpawnAnim` passes its cell.
pub(crate) fn trigger_play_anim_at_cell(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_type_index: i32,
    cell: (i16, i16),
    house: Option<InternedId>,
) -> bool {
    let Some(type_name) = rules.anim_type_runtime_key_by_index(anim_type_index) else {
        return false;
    };
    let Some([x, y, z]) = trigger_cell_coord(resolved_terrain.as_ref(), cell) else {
        return false;
    };
    let world_coord = AnimWorldCoord { x, y, z };
    let type_id = interner.intern(&type_name);
    let (rx, ry, sub_x, sub_y, level) = world_coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, level)
    };
    let id = match spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        AnimConstructorInput::Runtime,
        Some(&*houses),
    ) {
        Ok(id) => id,
        Err(_) => return false,
    };
    if rules.ares_form()
        && rules
            .art()
            .anim_runtime_config(&type_name)
            .is_some_and(|config| config.make_infantry > -1)
    {
        ares_set_make_inf_owner(
            &mut *substrate,
            &*interner,
            &mut *rng,
            &mut *houses,
            id,
            type_id,
            house,
            house,
            house,
            rules,
        );
    }
    substrate.set_anim_no_effects(id, true);
    true
}

/// The MoveFlash of `FootClass::ClickedAction_Cell`'s Move arm
/// (`0x004D7EB5..0x004D7F98`): `AnimClass(Rules+0xBB4, coord, 0, 1,
/// 0x600, 0, false)` at the clicked Cell's centre, on the ground
/// (`0x00578080`) and raised by the bridge deck when the Cell at that
/// coordinate (`0x00565730`) has flag 0x100. Campaign and skirmish
/// (GameMode 0 and 5) keep it an ordinary anim. LAN and online games make
/// it a local anim instead (`0x004D7F28..0x004D7F57`,
/// `0x004D7FA6..0x004D8062`), which only the clicking game runs and
/// draws. False when nothing is constructed.
///
/// RESIDUAL: a local anim runs the whole AnimClass::AI, as gamemd's does.
/// A MoveFlash type that damages, leaves a scorch or crater, spawns
/// particles, a `TrailerAnim=` or a `Next=` anim or marks `MakeInfantry=`
/// cells would change the clicking game alone, as in gamemd. Each layer keeps
/// its local anims in its own list (`DisplayLayers::local_members`), so a
/// local anim moves no shared member. Retail RING does none of these.
pub(crate) fn spawn_move_flash(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cell: (u16, u16),
    houses: Option<&Houses>,
) -> bool {
    if rules.general.move_flash.name.is_empty() {
        return false;
    }
    let Some(terrain) = resolved_terrain.as_ref() else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    // 0x004D7EC2..0x004D7EED: the signed Cell words, times 0x100, plus 0x80.
    let centre = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0 as i16),
            y: i32::from(cell.1 as i16),
        },
        0,
    );
    let Ok(mut z) = crate::sim::movement::ground_pose::query_ground_height(
        &cells,
        crate::sim::components::DriveCoord {
            x: centre.x,
            y: centre.y,
            z: 0,
        },
    ) else {
        return false;
    };
    let target = cells.lookup_world(centre.x, centre.y);
    if cells.flags(target) & 0x100 != 0 {
        z = crate::sim::movement::ground_pose::deck_surface_z(&cells, target, z);
    }
    let world_coord = AnimWorldCoord {
        x: centre.x,
        y: centre.y,
        z,
    };
    let local = !session.game_mode().is_single_player();
    let name = &rules.general.move_flash.name;
    // `resolve_type_handles` interned it; a local flash never adds a
    // name, which the other games would lack.
    let type_id = if local {
        let Some(type_id) = interner.get(name) else {
            log::debug!("MoveFlash [{name}] was not interned with the type handles");
            return false;
        };
        type_id
    } else {
        interner.intern(name)
    };
    let (rx, ry, sub_x, sub_y, level) = world_coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, level)
    };
    let constructor = if local {
        AnimConstructorInput::Local
    } else {
        AnimConstructorInput::Runtime
    };
    match spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        constructor,
        houses,
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("MoveFlash did not construct: {error}");
            false
        }
    }
}

/// Execute58 MeteorShower6E2C40..6E2E12 (Steam gamemd). Literal types
/// are find-only; raw signed XY remainders precede each constructor, whose
/// launch/Start draws are visible to the following selection. 842AFC holds
/// [1,5,9,15]. No House, SuperWeapon, no-effects flag or per-piece delay.
pub(crate) fn trigger_meteor_shower(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    intensity: i32,
    waypoint: i32,
) -> bool {
    let Some(base) = usize::try_from(intensity)
        .ok()
        .and_then(|i| [1i32, 5, 9, 15].get(i).copied())
    else {
        return false;
    };
    let Some([x, y, z]) = trigger_waypoint_coord(session, resolved_terrain.as_ref(), waypoint)
    else {
        return false;
    };
    let count = base.wrapping_add(crate::sim::rng::abs_before_modulo(rng.next_u32(), 3));
    let spread = count.wrapping_mul(70);
    for _ in 0..count {
        let dx = (rng.next_u32() as i32).wrapping_rem(spread);
        let dy = (rng.next_u32() as i32).wrapping_rem(spread);
        let mut coord = AnimWorldCoord {
            x: x.wrapping_add(dx),
            y: y.wrapping_add(dy),
            z,
        };
        coord.z = crate::sim::projectile::projectile_ground_z(
            resolved_terrain.as_ref(),
            &effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy),
            crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
        );
        let name = if crate::sim::rng::abs_before_modulo(rng.next_u32(), 2) == 0 {
            "METSMALL"
        } else {
            "METLARGE"
        };
        //422B20 is find-only. An orphan ART section is not a registered
        //AnimType; safe Rust refuses the native invalid array access.
        if !rules.anim_type_names.contains(name) {
            return false;
        }
        if !spawn_named_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            name,
            coord,
            0,
            0x600,
            0,
        ) {
            return false;
        }
    }
    true
}

impl Simulation {
    /// TAction8 DropZoneFlare6E1CC0: its tail waypoint, inline ground/bridge
    ///coordinate, Rules+147C, then Anim421EA0(delay0,loop1,flags600). The
    ///post-constructor +198 write leaves first Start and DropZone reveal live.
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_drop_zone_flare(&mut self, rules: &RuleSet, waypoint: i32) -> bool {
        trigger_drop_zone_flare(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            waypoint,
            Some(&self.houses),
        )
    }
}

/// TAction8 DropZoneFlare6E1CC0: its tail waypoint, inline ground/bridge
///coordinate, Rules+147C, then Anim421EA0(delay0,loop1,flags600). The
///post-constructor +198 write leaves first Start and DropZone reveal live.
pub(crate) fn trigger_drop_zone_flare(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    waypoint: i32,
    houses: Option<&crate::sim::houses::Houses>,
) -> bool {
    let Some(type_name) = rules.general.drop_zone_anim.as_deref() else {
        //Native would pass the null pointer to the constructor.
        return false;
    };
    let Some([x, y, z]) = trigger_waypoint_coord(session, resolved_terrain.as_ref(), waypoint)
    else {
        return false;
    };
    let world_coord = AnimWorldCoord { x, y, z };
    let type_id = interner.intern(type_name);
    let (rx, ry, sub_x, sub_y, level) = world_coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, level)
    };
    let id = match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        houses,
    ) {
        Ok(id) => id,
        Err(_) => return false,
    };
    substrate.set_anim_no_effects(id, true);
    true
}

/// Anim ctor42264D..4226BF: the bound DropZone type reveals twice for
///the current House. Rules+14BC is converted from leptons by signed /256;
///the existing Map5678E0 owner handles height, allies and notifications.
/// Every native client reveals for its own PlayerPtr, so a network game
/// reveals for each human House ([`Self::represented_player_maps`]).
pub(super) fn reveal_drop_zone_from_anim(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    world: AnimWorldCoord,
) {
    let mut owners = represented_player_maps(session, &*houses);
    // VERA-only: a Wasm module seat's map reveals it as a player's does.
    crate::sim::world::add_module_seats(&mut owners, &*houses);
    // Preserve large positive inputs through the narrower Rust parameter;
    // Map567A3E/the shared reveal owner still applies the native cap10.
    let radius = (rules.general.drop_zone_radius / 256).min(i32::from(u16::MAX));
    let Ok(radius) = u16::try_from(radius) else {
        //Negative radii index before native's spiral table; keep the
        //existing RevealArea owner's safe supported-range boundary.
        return;
    };
    let (x, y) = crate::sim::movement::coord_cell(crate::sim::components::DriveCoord {
        x: world.x,
        y: world.y,
        z: world.z,
    });
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    for owner in owners {
        let clients = fog_viewers(session, &*houses, &*reveal_viewers);
        // A Wasm module seat reveals on its own map alone: the players'
        // maps took their own reveal.
        let viewers: std::sync::Arc<[_]> =
            if crate::sim::world::computer_seat_map(session, &*houses, owner) {
                std::sync::Arc::from([owner])
            } else {
                reveal_viewers.direct(alliances.as_map(), owner, &config, interner, &clients)
            };
        for final_pass in [false, true] {
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                &viewers,
                (x as u16, y as u16),
                world.z,
                radius,
                None,
                final_pass,
                &config,
                crate::sim::world::UninitContext::new(rules),
                crate::sim::vision::MapRevealProjection::Transient,
                session.current_house(),
            );
        }
    }
}

/// One port of Anim421EA0 for runtime and authored-load producers. An
/// assigned identity skips only42203D; preconsumed death-debris input also
/// retains draws already taken at that producer's native boundary.
pub(crate) fn spawn_anim_at_world_with_constructor(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    scenario_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    descriptor: AnimClassSpawnDescriptor,
    world_coord: AnimWorldCoord,
    constructor: AnimConstructorInput,
    houses: Option<&Houses>,
) -> Result<AnimId, AnimSpawnError> {
    spawn_anim_at_world_with_constructor_houses(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        scenario_rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world_coord,
        constructor,
        houses,
    )
}

/// [`spawn_anim_at_world_with_constructor`] carrying the `Houses` owner
/// resolver into a constructor-time `AnimClass::Start`/`Middle` callback.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_anim_at_world_with_constructor_houses(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    scenario_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    descriptor: AnimClassSpawnDescriptor,
    world_coord: AnimWorldCoord,
    constructor: AnimConstructorInput,
    houses: Option<&Houses>,
) -> Result<AnimId, AnimSpawnError> {
    // Anim42203D assigns before registry insertion and RandomRate4221F5.
    // Death debris may already have constructed at its pick/draw boundary.
    let native_unique_id = match constructor {
        AnimConstructorInput::AssignedIdentity(id) => id,
        AnimConstructorInput::Preconsumed(draws) => draws
            .native_unique_id
            .unwrap_or_else(|| next_native_runtime_id(&mut *native_unique_ids_slot)),
        AnimConstructorInput::Runtime => next_native_runtime_id(&mut *native_unique_ids_slot),
        // ClickedAction_Cell sets Scenario+0x214 to -3 around the
        // constructor (0x004D7F42) and restores it after (0x004D7FCB), so
        // NextUniqueID's pre-increment (0x0068BCB0) gives the flash -2,
        // the id the sync checksum skips, and the counter stays put.
        AnimConstructorInput::Local | AnimConstructorInput::Presentation => {
            crate::sim::multiplayer_checksum::SYNC_EXEMPT_ANIM_ID
        }
    };
    let presentation = matches!(constructor, AnimConstructorInput::Presentation);
    let local = presentation || matches!(constructor, AnimConstructorInput::Local);
    // The MoveFlash alone runs in the clicking game only; a presentation
    // anim runs in every game alike, so it may name what it plays.
    let private = local && !presentation;
    // Borrowed from the rules, which outlive the spawn: the record is
    // only read. Found by the type id's handle, matched as the name is.
    let config_handle = interner
        .anim_type_config_handle(descriptor.type_name, rules)
        .ok_or(AnimSpawnError::MissingType(descriptor.type_name))?;
    let config = rules.art().anim_config(config_handle);
    // The refusals name the type in uppercase, as the ART key is written.
    let (effective_end, effective_loop_end) = effective_bounds(config).ok_or_else(|| {
        AnimSpawnError::UnboundType(interner.resolve(descriptor.type_name).to_ascii_uppercase())
    })?;
    let reverse = descriptor.reverse || config.reverse;
    // VERA-only: a local anim never adds a name to the interner, which the
    // other games would lack; a StopSound name not yet interned is left out.
    let stop_sound_id = config.stop_sound.as_deref().and_then(|sound| {
        if private {
            interner.get(sound)
        } else {
            Some(interner.intern(sound))
        }
    });
    if presentation {
        intern_presentation_chain(&mut *interner, rules, config);
    }
    let stable_id = if local {
        substrate.anims.allocate_local_id()
    } else {
        substrate.allocate_stable_id()
    };
    if substrate.anims.contains_key(stable_id) || substrate.entities.contains(stable_id) {
        return Err(AnimSpawnError::DuplicateId(stable_id));
    }
    let object = AnimObject {
        stable_id,
        native_unique_id,
        type_id: descriptor.type_name,
        world_coord,
        draw_flags: descriptor.draw_flags,
        // Anim42219E: a zero constructor argument reads Type+348;
        // explicit nonzero producer adjustments take precedence.
        z_adjust: if descriptor.z_adjust == 0 {
            config.z_adjust
        } else {
            descriptor.z_adjust
        },
        remap: None,
        effective_end,
        effective_loop_end,
        runtime: AnimRuntime {
            current_frame: if reverse {
                effective_loop_end.wrapping_sub(1)
            } else {
                0
            },
            frame_step: if reverse { -1 } else { 1 },
            delay_remaining: i32::from(descriptor.delay),
            rate_reload: 0,
            frame_timer: CdTimer::default(),
            loop_remaining: native_loop_remaining(config.loop_count, descriptor.loop_count),
            first_ai_guard: true,
            constructor_reverse: descriptor.reverse,
            inactive: false,
            paused: false,
            is_veins: config.is_veins,
            temporal_paused: false,
        },
        draw_runtime: descriptor.draw_runtime,
        viewer_hidden: None,
        use_cell_drawer: descriptor.use_cell_drawer,
        terrain_attached: descriptor.terrain_attached,
        no_effects: false,
        damage_accumulator: NativeF64Bits::ONE,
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
        start_sound_active: false,
        stop_sound_id,
        display: AnimDisplayState {
            marked_on_map: false,
            // 0x004D7F57 writes -5000 to the MoveFlash type's YSortAdjust
            // (+0x340) before a local flash's constructor. RESIDUAL: gamemd
            // keeps that write on the type, so later anims of the type
            // sort with it too; VERA gives it to the flash alone. Retail
            // MoveFlash is RING, which nothing else makes, in Air.
            y_sort_adjust: if private { -5000 } else { config.y_sort_adjust },
        },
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
        presentation: presentation.then_some(None),
        presentation_order: 0,
        owner_dead_on_attach: false,
        firing_anim: None,
        cloak_detach_exempt: false,
        attached_system: None,
        is_techno_trailer_anim: false,
    };
    // The insert must run in every build profile: wrapped in
    // `debug_assert!` it was compiled out of release binaries and no
    // scheduler anim ever existed in a shipped build.
    let previous = substrate.anims.insert(object);
    debug_assert!(previous.is_none());
    let draws = match constructor {
        AnimConstructorInput::Preconsumed(draws) => draws,
        // A type whose constructor draws nothing needs no stream: the
        // local copy below would be thrown away unread.
        AnimConstructorInput::Local | AnimConstructorInput::Presentation
            if !constructor_draws(config) =>
        {
            AnimConstructorDraws::default()
        }
        AnimConstructorInput::Runtime
        | AnimConstructorInput::AssignedIdentity(_)
        | AnimConstructorInput::Local
        | AnimConstructorInput::Presentation => {
            // VERA-only: a local anim draws from a copy, so the other
            // games' Scenario RNG stays in step. gamemd draws from the
            // shared one; retail RING has no draw (no `RandomRate=`).
            let mut copy;
            let rng = if local {
                copy = scenario_rng.clone();
                &mut copy
            } else {
                &mut *scenario_rng
            };
            match anim_constructor_draws(config, world_coord, rng) {
                Ok(draws) => draws,
                Err(error) => {
                    // VERA's explicit unsupported-arithmetic failure precedes
                    // Reveal. The original constructor ID remains spent.
                    substrate.anims.remove(stable_id);
                    return Err(AnimSpawnError::LaunchOutOfDomain(
                        interner.resolve(descriptor.type_name).to_ascii_uppercase(),
                        error,
                    ));
                }
            }
        }
    };
    let rate_reload = Simulation::anim_rate(session, config, draws.random_rate);
    let frame_timer = CdTimer::started(session.binary_frame() as i32, i32::from(rate_reload));
    let registered = substrate
        .anims
        .get_mut(stable_id)
        .expect("new Anim registry entry");
    registered.runtime.rate_reload = rate_reload;
    registered.runtime.frame_timer = frame_timer;
    let has_extras = draws.bounce.is_some();
    registered.bounce = draws.bounce;
    // Meteor422433 moves Object.Location to the computed launch point
    // before Reveal/Start; ordinary Bouncer keeps the supplied location
    // while its physics starts ten leptons higher.
    if config.is_meteor
        && let Some(body) = registered.bounce
    {
        let start = body.position_leptons();
        registered.world_coord = AnimWorldCoord {
            x: start.x,
            y: start.y,
            z: start.z,
        };
    }
    let initial_world_coord = registered.world_coord;
    // Phobos `AnimClass_CTOR_CreateUnit_MarkOccupationBits` (hook
    // `0x004226F0`): a `CreateUnit=` anim marks its cell at construction.
    if rules.phobos() && !presentation && config.phobos_create_unit_type.is_some() {
        let occupation_coords =
            Simulation::create_unit_occupation_coords(resolved_terrain, initial_world_coord);
        Simulation::apply_make_infantry_raw_occupation(
            substrate,
            resolved_terrain,
            occupation_coords,
            AnimOccupationOperation::Mark,
        );
    }
    // Native registry insertion precedes Reveal, and Reveal precedes the
    // delay-zero constructor-time Start call. A producer's attach then
    // removes the Anim from Display and submits it to Ground again, so
    // Reveal's own submit is left out when nothing before the attach can
    // read or change Display. Start's Middle can mark the ground and make
    // particles before the producer attaches its receiver; its mineral
    // tail waits for the world ([`AnimFollowUp::ChainReaction`]).
    let start_reaches_display = descriptor.delay == 0
        && middle_frame(config).is_none()
        && (config.scorch
            || config.crater
            || (config.spawns_particle.is_some() && config.num_particles > 0));
    let attaches = descriptor.owner.is_some_and(|owner| {
        anim_owner_coords(
            &substrate.entities,
            &*terrain_objects,
            resolved_terrain.as_ref(),
            owner,
        )
        .is_some()
    });
    reveal_anim(
        substrate,
        &*interner,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        resolved_terrain.as_ref(),
        alpha_shapes,
        stable_id,
        rules,
        !attaches || start_reaches_display,
    );
    //42264D..4226BF reveals DropZone before the constructor-time Start;
    // the world reveals it after the turn ([`AnimFollowUp`]).
    if interner.is_drop_zone_anim(config_handle, rules) {
        substrate
            .anims
            .push_follow_up(AnimFollowUp::RevealDropZone(initial_world_coord));
    }
    if descriptor.delay == 0 {
        anim_start(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            scenario_rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            session.binary_frame(),
            stable_id,
            config,
            rules,
            Some(rules.overlay_registry()),
            houses,
        );
    }
    if let Some(owner) = descriptor.owner {
        set_anim_owner_object(
            &mut *substrate,
            &*interner,
            &mut *terrain_objects,
            resolved_terrain.as_ref(),
            stable_id,
            Some(owner),
            rules,
        );
    }
    // Phobos `AnimExt::CreateAttachedSystem` (`Ext/Anim/Body.cpp:47..57`):
    // an `AttachedSystem=` type builds its particle system with the anim as
    // the native owner pointer.
    if rules.phobos()
        && !presentation
        && let Some(system_type) = config
            .phobos_attached_system
            .as_deref()
            .and_then(|name| rules.ps_type_id_by_name(name))
    {
        // Phobos `AnimExt::InitializeConstants`: Bouncer=/IsMeteor= (HasExtras)
        // anims defer creation to `AnimClass_BounceAI_AttachedSystem`
        // (`0x00423939`, [`Self::anim_bounce_step`]) because constructing a
        // particle system inside their constructor disrupts the debris anim.
        if !has_extras {
            phobos_create_attached_system(
                substrate,
                &*interner,
                &mut *terrain_objects,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                resolved_terrain,
                alpha_shapes,
                system_type,
                stable_id,
                initial_world_coord,
                rules,
            );
        }
    }
    Ok(stable_id)
}

/// Phobos `AnimExt::CreateAttachedSystem` (`Ext/Anim/Body.cpp:47..57`):
/// builds the type's `AttachedSystem=` particle system at the anim's absolute
/// coordinate and current cell, with the animation as native owner pointer,
/// empty target coordinates, and no house.
#[allow(clippy::too_many_arguments)]
pub(super) fn phobos_create_attached_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    system_type: crate::rules::particle_system_type::ParticleSystemTypeId,
    anim_id: AnimId,
    coord: AnimWorldCoord,
    rules: &RuleSet,
) {
    if substrate
        .anims
        .get(anim_id)
        .is_none_or(|anim| anim.attached_system.is_some())
    {
        return;
    }
    let target = Simulation::map_coord_cell(resolved_terrain, coord.x, coord.y)
        .map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y));
    let system = crate::sim::particles::spawn::spawn_particle_system_with_owner_anim(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        resolved_terrain.as_ref(),
        alpha_shapes,
        system_type,
        glam::IVec3::new(coord.x, coord.y, coord.z),
        target,
        None,
        glam::IVec3::ZERO,
        None,
        Some(anim_id),
        rules,
    );
    if let Some(anim) = substrate.anims.get_mut(anim_id) {
        anim.attached_system = system;
    }
}

/// Exact final-Init scalar deletion selector for first-sweep tile Anims.
/// Removal rechecks the compacted registry slot and never enters the
/// ordinary Destroy/UnInit pending-delete path.
pub(crate) fn scalar_delete_load_terrain_anims(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    expiry_listeners: &mut ExpiryListeners,
    alpha_shapes: &mut AlphaShapes,
) -> usize {
    let mut index = 0;
    let mut removed = 0;
    while let Some(id) = substrate.anims.key_at(index) {
        let terrain_attached = substrate
            .anims
            .get(id)
            .is_some_and(|anim| anim.terrain_attached);
        if !terrain_attached {
            index += 1;
            continue;
        }
        // MapClass::InitCellAttributes568BB0 uses the same scalar
        // destructor4228E0: Release406060, without StopSound.
        scalar_delete_anim(
            substrate,
            terrain_objects,
            fog,
            sounds,
            projectiles,
            expiry_listeners,
            alpha_shapes,
            id,
        );
        removed += 1;
    }
    removed
}

/// One Map565730 lookup and Cell+44/+11E read. Live IsAnimatedTiberium
/// AI424402 and post-load426224 use this same real/dummy field owner.
pub(super) fn anim_cell_overlay_fields(
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    location: AnimWorldCoord,
) -> (Option<crate::rules::overlay_types::OverlayId>, u8) {
    let grid_fields = |(rx, ry): (u16, u16)| {
        overlays
            .filter(|grid| rx < grid.width() && ry < grid.height())
            .map(|grid| {
                let cell = grid.cell(rx, ry);
                (cell.overlay_id, cell.overlay_data)
            })
    };
    match resolved_terrain.as_ref() {
        Some(terrain) => {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            match cells.lookup_world(location.x, location.y) {
                cell @ crate::map::cell_index::NativeCellIdentity::Real(_) => {
                    let (rx, ry) = cells.coord(cell);
                    grid_fields((rx as u16, ry as u16)).unwrap_or((None, 0))
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => cells.dummy().overlay_fields(),
            }
        }
        None => Simulation::map_coord_cell(resolved_terrain, location.x, location.y)
            .and_then(grid_fields)
            .unwrap_or_else(|| {
                effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy)
                    .overlay_fields()
            }),
    }
}

/// Cell485020 value from raw Location via Object5F6960: two Map565730
/// lookups. Keep its first lookup separate from the shared field read.
pub(super) fn anim_cell_tiberium_value(
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    location: AnimWorldCoord,
    rules: &RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Result<i32, TiberiumImageError> {
    if let Some(terrain) = resolved_terrain.as_ref() {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let _ = cells.lookup_world(location.x, location.y);
    }
    let (overlay_id, overlay_data) =
        anim_cell_overlay_fields(resolved_terrain, shared_cell_dummy, overlays, location);
    crate::map::tiberium_cell::tiberium_value(
        overlay_id,
        overlay_data,
        overlay_registry,
        &rules.tiberium_types,
    )
}

/// Anims_Refresh_Tiberium_LightConverts4261D0, after user-load lighting:
/// all flagged stored Anims sample raw Location, including inactive and
/// attached entries. Non-resource cells keep the prior Convert. This is not
/// the live AI's virtual coordinate minus384, and does not alter timers,
/// intensity, depth, attachment or RNG.
pub(crate) fn refresh_animated_tiberium_after_load(
    anims: &mut AnimStore,
    interner: &StringInterner,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Result<(), TiberiumImageError> {
    // Remap writes have no callbacks. Snapshot the selected coordinates
    // in storage order so the shared setter retains touch invalidation.
    let candidates: Vec<_> = anims
        .iter()
        .filter(|(_, anim)| {
            interner
                .anim_type_config(anim.type_id, rules)
                .is_some_and(|config| config.is_animated_tiberium)
        })
        .map(|(&id, anim)| (id, anim.world_coord))
        .collect();
    for (id, location) in candidates {
        let (Some(overlay), _) =
            anim_cell_overlay_fields(resolved_terrain, shared_cell_dummy, overlays, location)
        else {
            continue;
        };
        let Some(kind) =
            overlay_registry.tiberium_type_for_overlay(&rules.tiberium_types, overlay)?
        else {
            continue;
        };
        let tiberium = rules
            .tiberium_types
            .get(kind)
            .ok_or(TiberiumImageError::MissingType(kind))?;
        if let Ok(index) = u8::try_from(tiberium.color_scheme() / 2) {
            assert!(anims.set_anim_remap(
                id,
                AnimRemap::ColorScheme(crate::rules::house_colors::HouseColorIndex(index)),
            ));
        }
    }
    Ok(())
}

impl Simulation {}

/// Original43B5E0: caller supplies the target's GetCoords and the name;
/// construct delay0/loop1/flags600, then SetBullet424C90, SetHouse424CA0
/// and hidden+19D. PointerExpired425150 owns the eventual bullet detach.
pub(crate) fn spawn_bullet_warning(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: &str,
    world: AnimWorldCoord,
    bullet: u64,
    house: InternedId,
    houses: Option<&crate::sim::houses::Houses>,
) -> Option<AnimId> {
    let type_name = interner.intern(name);
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    let id = match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
        houses,
    ) {
        Ok(id) => id,
        Err(_) => return None,
    };
    substrate.set_anim_attached_bullet(id, Some(bullet));
    substrate.set_anim_owner_house(id, house);
    substrate.set_anim_hidden(id, true);
    Some(id)
}

impl Simulation {
    /// `0x0043B4C0`, the test `AnimClass::AI` runs every frame for an anim
    /// whose type sets `PsiWarning=` (`AnimTypeClass+0x373`,
    /// `0x00423B29..0x00423B5C`) and stores negated as the hidden byte
    /// `+0x19D`: does `viewer` (native asks for the local player,
    /// `0x00A83D4C`) detect the anim? Not when it is allied with the anim's
    /// House (`HouseClass::IsAlliedWith @ 0x004F9A50`, null not allied).
    /// Otherwise, when one of its PsychicDetection buildings
    /// ([`Simulation::psychic_detection_sites`]) is operational and its
    /// GetCoords lies within the radius in leptons (`<< 8`, `jle` at
    /// `0x0043B5A9`) of the centre of the anim's cell (`MapClass::operator[]
    /// @ 0x00565730`, `CellClass::Get_Center_Coords @ 0x00480A30`), measured
    /// as `CoordStruct::Distance3D` (inline at `0x0043B547..0x0043B593`).
    /// The answer depends on the local player, so the presentation asks it
    /// in place of the hidden flag. Evidence: instruction reading only; no
    /// native run compares the distance's rounding at the radius edge.
    pub fn psi_warning_detected_by(
        &self,
        viewer: InternedId,
        anim: &AnimObject,
        rules: &RuleSet,
    ) -> bool {
        psi_warning_detected_by(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &self.power_states,
            self.session.binary_frame(),
            viewer,
            anim,
            rules,
        )
    }
}

/// `0x0043B4C0`, the test `AnimClass::AI` runs every frame for an anim
/// whose type sets `PsiWarning=` (`AnimTypeClass+0x373`,
/// `0x00423B29..0x00423B5C`) and stores negated as the hidden byte
/// `+0x19D`: does `viewer` (native asks for the local player,
/// `0x00A83D4C`) detect the anim? Not when it is allied with the anim's
/// House (`HouseClass::IsAlliedWith @ 0x004F9A50`, null not allied).
/// Otherwise, when one of its PsychicDetection buildings
/// ([`Simulation::psychic_detection_sites`]) is operational and its
/// GetCoords lies within the radius in leptons (`<< 8`, `jle` at
/// `0x0043B5A9`) of the centre of the anim's cell (`MapClass::operator[]
/// @ 0x00565730`, `CellClass::Get_Center_Coords @ 0x00480A30`), measured
/// as `CoordStruct::Distance3D` (inline at `0x0043B547..0x0043B593`).
/// The answer depends on the local player, so the presentation asks it
/// in place of the hidden flag. Evidence: instruction reading only; no
/// native run compares the distance's rounding at the radius edge.
pub fn psi_warning_detected_by(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    power_states: &PowerStates,
    binary_frame: u32,
    viewer: InternedId,
    anim: &AnimObject,
    rules: &RuleSet,
) -> bool {
    if anim.owner_house.is_some_and(|house| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            viewer,
            house,
        )
    }) {
        return false;
    }
    let terrain = resolved_terrain;
    let at = anim_world_coords(anim, entities, terrain);
    // The lookup stamps the fallback CellClass on a miss, as native's
    // does. The presentation asks this, so the stamp stays private to
    // the query: drawing must not change the simulation.
    let cell = effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy).detached(|| {
        crate::sim::projectile::cell_ground_coord(terrain, (at.x / 256) as u16, (at.y / 256) as u16)
    });
    psychic_detection_sites(
        entities,
        interner,
        resolved_terrain,
        power_states,
        binary_frame,
        viewer,
        rules,
    )
    .any(|(site, radius)| {
        crate::util::native_x87::distance_3d_leptons(
            [site.x, site.y, site.z],
            [cell.x, cell.y, cell.z],
        ) <= radius
    })
}

impl Simulation {
    /// `new AnimClass(AnimTypes[FindIndex(name)], &coord, delay, 1, flags,
    /// zAdjust, 0)`: a landing chunk's follow-up anims and the rocket puffs of
    /// Rocket Process and the spawn manager's Boomer launch. A type that never
    /// bound constructs nothing. This optional-effect boundary also reports
    /// and refuses an invalid Tiberium Image reached during the child's Start;
    /// the core constructor and the live Anim visitor return that error.
    #[cfg(test)]
    pub(crate) fn spawn_named_anim<'k>(
        &mut self,
        rules: &RuleSet,
        type_name: impl Into<InternKey<'k>>,
        coord: AnimWorldCoord,
        delay: u16,
        draw_flags: u32,
        z_adjust: i32,
    ) -> bool {
        spawn_named_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            type_name,
            coord,
            delay,
            draw_flags,
            z_adjust,
        )
    }
}

/// `new AnimClass(AnimTypes[FindIndex(name)], &coord, delay, 1, flags,
/// zAdjust, 0)`: a landing chunk's follow-up anims and the rocket puffs of
/// Rocket Process and the spawn manager's Boomer launch. A type that never
/// bound constructs nothing. This optional-effect boundary also reports
/// and refuses an invalid Tiberium Image reached during the child's Start;
/// the core constructor and the live Anim visitor return that error.
pub(crate) fn spawn_named_anim<'k>(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: impl Into<InternKey<'k>>,
    coord: AnimWorldCoord,
    delay: u16,
    draw_flags: u32,
    z_adjust: i32,
) -> bool {
    spawn_named_anim_with_owner(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        type_name,
        coord,
        delay,
        draw_flags,
        z_adjust,
        NamedAnimOwner::Direct(None),
    )
}

/// How a just-constructed anim receives its owner.
#[derive(Clone, Copy)]
pub(crate) enum NamedAnimOwner<'a> {
    /// Kratos' post-constructor `pAnim->Owner = owner` write.
    Direct(Option<crate::sim::intern::InternedId>),
    /// Phobos `AnimExt::SetAnimOwnerHouseKind(pAnim, owner, nullptr, false,
    /// true)`: resolve the type's `CreateUnit.Owner`/`MakeInfantryOwner`
    /// selector over `owner`, assign it and its colour remap.
    PhobosSetAnimOwnerHouseKind {
        owner: Option<crate::sim::intern::InternedId>,
        houses: &'a Houses,
    },
    /// `AnimExt::CreateRandomAnim(list, coords, pTechno, pHouse, true)`:
    /// `SetAnimOwnerHouseKind` with `pHouse` as default owner, then
    /// `SetInvoker(pTechno, pHouse)`.
    PhobosRandomAnimWithInvoker {
        owner: Option<crate::sim::intern::InternedId>,
        invoker: Option<u64>,
        invoker_house: Option<crate::sim::intern::InternedId>,
        owned_object: bool,
        houses: &'a Houses,
    },
}

/// [`spawn_named_anim`] plus the post-constructor owner tail: Kratos'
/// `pAnim->Owner = owner` write (`AnimExtHook.cpp` `0x423CD5`) or Phobos'
/// `SetAnimOwnerHouseKind`.
pub(crate) fn spawn_named_anim_with_owner<'k>(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: impl Into<InternKey<'k>>,
    coord: AnimWorldCoord,
    delay: u16,
    draw_flags: u32,
    z_adjust: i32,
    owner: NamedAnimOwner<'_>,
) -> bool {
    let type_name = type_name.into();
    let type_id = interner.intern_key(type_name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay,
        loop_count: 1,
        draw_flags,
        z_adjust,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    match spawn_anim_at_world_with_constructor_houses(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
        AnimConstructorInput::Runtime,
        match owner {
            NamedAnimOwner::PhobosSetAnimOwnerHouseKind { houses, .. }
            | NamedAnimOwner::PhobosRandomAnimWithInvoker { houses, .. } => Some(houses),
            NamedAnimOwner::Direct(_) => None,
        },
    ) {
        Ok(anim) => {
            match owner {
                NamedAnimOwner::Direct(Some(house)) => {
                    substrate.set_anim_owner_house(anim, house);
                }
                NamedAnimOwner::Direct(None) => {}
                NamedAnimOwner::PhobosSetAnimOwnerHouseKind {
                    owner: owner_house,
                    houses,
                } => {
                    apply_phobos_set_anim_owner_house_kind(
                        &mut *substrate,
                        &*interner,
                        rng,
                        houses,
                        anim,
                        type_id,
                        rules,
                        owner_house,
                    );
                }
                NamedAnimOwner::PhobosRandomAnimWithInvoker {
                    owner: owner_house,
                    invoker,
                    invoker_house,
                    owned_object,
                    houses,
                } => {
                    apply_phobos_set_anim_owner_house_kind(
                        &mut *substrate,
                        &*interner,
                        rng,
                        houses,
                        anim,
                        type_id,
                        rules,
                        owner_house,
                    );
                    if owned_object {
                        set_anim_owner_object(
                            &mut *substrate,
                            &*interner,
                            terrain_objects,
                            resolved_terrain.as_ref(),
                            anim,
                            invoker,
                            rules,
                        );
                    }
                    substrate.set_anim_invoker(anim, invoker, invoker_house);
                }
            }
            true
        }
        Err(error) => {
            log::debug!(
                "anim [{}] did not construct: {error}",
                interner.key_name(type_name)
            );
            false
        }
    }
}

/// The type's effective End and LoopEnd, or `None` when its ART body was read
/// but no SHP frame count was bound.
pub(crate) fn effective_bounds(config: &AnimTypeRuntimeConfig) -> Option<(i32, i32)> {
    if !config.art_body_read {
        return Some((config.end, config.loop_end));
    }
    let raw = config.raw_shp_frame_count?;
    let effective_end = if config.end == -1 {
        if config.shadow { raw / 2 } else { raw }
    } else {
        config.end
    };
    let effective_loop_end = if config.loop_end == -1 {
        effective_end
    } else {
        config.loop_end
    };
    Some((effective_end, effective_loop_end))
}

/// The Scenario draws `AnimClass::AnimClass @ 0x00421EA0` takes, in order:
/// the `RandomRate=` pick (`0x004221F5`; none when the clamped bounds are
/// equal, as for every stock debris chunk), then the `Bouncer=` arm's launch
/// (`0x004224D9..0x00422648`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnimConstructorDraws {
    /// Present when a producer has already crossed Anim42203D. Admission must
    /// retain that constructor identity rather than consume the cursor again.
    pub(crate) native_unique_id: Option<i32>,
    /// The drawn `RandomRate=` delay in logic frames, before normalization.
    pub random_rate: Option<u16>,
    pub bounce: Option<BounceState>,
}

/// Transient entry state for the single Anim constructor; never simulation
/// state. Fresh map loading may already own the Abstract ID, while death debris
/// may have crossed both identity and RNG boundaries before registry admission.
#[derive(Debug, Clone, Copy)]
pub(crate) enum AnimConstructorInput {
    Runtime,
    AssignedIdentity(i32),
    Preconsumed(AnimConstructorDraws),
    /// A local anim ([`AnimStore`]'s `local`): the LAN and online MoveFlash
    /// of [`Simulation::spawn_move_flash`].
    Local,
    /// A presentation anim: a local anim of a type that changes nothing but
    /// its own picture ([`crate::rules::art_data::ArtRegistry::anim_presentation_only`]),
    /// which every game makes alike. It takes no Display slot, no Logic slot,
    /// no unique id and no Scenario draw, and nothing in the simulation holds
    /// it; the picture draws it where Display would hold it
    /// (`Simulation::picture_draw_order`).
    ///
    /// VERA-only sim-scale deviation, on in real matches
    /// ([`Simulation::present_effect_anims`]): gamemd keeps every muzzle flash and
    /// impact anim in Display (Ground's sorted vector) and Logic and gives each
    /// a unique id. Leaving them out changes the unique ids and the Ground order
    /// later objects take, and the state hash and sync checksum with them; a
    /// player sees the same picture. RESIDUAL: such an anim does not raise its
    /// owner's attached-Anim flag (Object+84, `SetOwnerObject @ 0x00424B50`),
    /// whose only reader caps the fall rate (`ObjectFall`); trigger: a Techno
    /// that starts falling within a few frames of firing; effect: it falls at
    /// the ordinary rate; frequency: rare (a bridge collapsing under a firing
    /// unit). The presentation owner index retires an attached effect at
    /// detach time, including entry into a transport or a garrison.
    Presentation,
}

/// Take the constructor's draws for an anim of `config` at `coord`.
///
/// IsMeteor4222FF takes the shared meteor launch prefix (three raw draws),
/// then Bounce4397E0's three axis draws, with no angular velocity. RandomRate
/// still precedes those calls; equal rate bounds make a request without a draw.
pub(crate) fn anim_constructor_draws(
    config: &AnimTypeRuntimeConfig,
    coord: AnimWorldCoord,
    rng: &mut crate::sim::rng::SimRng,
) -> Result<AnimConstructorDraws, NativeX87Error> {
    let random_rate = anim_random_rate(config, rng);
    let bounce = if config.is_meteor {
        let launch = crate::sim::bounce::meteor_launch(
            glam::IVec3::new(coord.x, coord.y, coord.z),
            // 4223D8: a literal lifetime that only places the start.
            70,
            config.min_z_vel,
            config.max_xy_vel,
            rng,
        )?;
        Some(BounceState::init(
            launch.start,
            config.elasticity,
            BOUNCER_GRAVITY,
            NativeF64Bits::POSITIVE_ZERO,
            launch.velocity,
            NativeF64Bits::POSITIVE_ZERO,
            rng,
        )?)
    } else if config.bouncer {
        Some(bouncer_launch(config, coord, rng)?)
    } else {
        None
    };
    Ok(AnimConstructorDraws {
        native_unique_id: None,
        random_rate,
        bounce,
    })
}

/// Whether [`anim_constructor_draws`] takes any draw for `config`: only
/// `RandomRate=`, `IsMeteor=` and `Bouncer=` draw. Without them it returns
/// [`AnimConstructorDraws::default`] and leaves the stream as it was.
pub(super) fn constructor_draws(config: &AnimTypeRuntimeConfig) -> bool {
    config.random_rate_logic_frames.is_some() || config.is_meteor || config.bouncer
}

pub(super) fn anim_random_rate(
    config: &AnimTypeRuntimeConfig,
    rng: &mut crate::sim::rng::SimRng,
) -> Option<u16> {
    config
        .random_rate_logic_frames
        .map(|(low, high)| rng.next_range_u32_inclusive(u32::from(low), u32::from(high)) as u16)
}

impl crate::sim::world::Simulation {
    /// `trigger_play_anim_at_cell` on the world's owners: animation
    /// `anim_type_index` at `cell`, for `house`. Whether it played.
    pub fn play_anim_at_cell(
        &mut self,
        rules: &RuleSet,
        anim_type_index: i32,
        cell: (i16, i16),
        house: Option<InternedId>,
    ) -> bool {
        trigger_play_anim_at_cell(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.houses,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            anim_type_index,
            cell,
            house,
        )
    }
}
