//! VoxelAnim749F30's debris and meteor visit, the shared bounce-contact walk
//! and trigger action 43's constructor call.
//!
//! The object stays registered during constructors and damage callbacks.
//! Bounce owns physics; Object.Location advances only at the flight tail.
//! Remaining native paths: `StartSound=`, which the constructor plays into
//! the anim's sound handle (`0x00749838`, +0x114) and the AI keeps at the
//! anim's position (`0x00749F43`), and Trailer74A70E's distinct height
//! conversion: the trailer plays every `Trailer.SpawnDelay=` flight ticks
//! (default 2) at the shared anim coordinate. No retail [VoxelAnims] type
//! authors StartSound, and the ARTMD pieces that do author `TrailerAnim=`
//! still miss the native height.

use glam::IVec3;

use super::{FrameEffects, SimSoundEvent, Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_anim_type::VoxelAnimTypeId;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::bounce_landing_deck_z;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::bounce::BounceOutcome;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{
    CombatLightRequest, DamageWriteback, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags,
    TerrainDamageEvent, world_receiver,
};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::movement::ground_pose::{object_center_xy, position_world_xy};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimAiStep;
use crate::sim::voxel_anim::VoxelTypeDamage;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::cell_content::next_cell_object;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::sim_map_services::publish_tiberium_cells;
use crate::sim::world::sim_object_admission::emit_debris_voxel;
use crate::sim::world::techno_ai::bounce_cell_is_water;
use crate::sim::world::terrain_deformation::dig_meteor_craters;
use crate::sim::world::trigger_camera::trigger_waypoint_coord;

/// The native caller's packet and target-coordinate contract. Anim423A01
/// asks virtual GetCoords and supplies a fresh local damage value; Voxel
///74A8A9 reads Location and74A91B passes the shared Type field by address.
#[derive(Clone, Copy)]
pub(crate) enum BounceContactDamage {
    Anim(i32),
    /// The shared Type field, written back by each receiver.
    VoxelType(VoxelAnimTypeId),
    /// Ares 3.0 VoxelAnimClass_Update_Damage (1005D640, hook 0x74A884):
    /// the Voxel walk with a copy of the type's Damage per object, each
    /// object's successor read before its receiver.
    AresVoxel(i32),
}

impl Simulation {
    /// Current shared VoxelAnimType+2F0, including concrete receiver writes.
    pub fn voxel_type_damage(&self, type_id: VoxelAnimTypeId, rules: &RuleSet) -> i32 {
        voxel_type_damage(&self.voxel_type_damage, type_id, rules)
    }
}

/// Current shared VoxelAnimType+2F0, including concrete receiver writes.
pub fn voxel_type_damage(
    voxel_type_damage: &VoxelTypeDamage,
    type_id: VoxelAnimTypeId,
    rules: &RuleSet,
) -> i32 {
    voxel_type_damage.get(type_id, rules.voxel_anim_type(type_id).damage)
}

pub(crate) fn write_voxel_type_damage(
    voxel_type_damage: &mut VoxelTypeDamage,
    type_id: VoxelAnimTypeId,
    value: i32,
    rules: &RuleSet,
) {
    let kind = rules.voxel_anim_type(type_id);
    voxel_type_damage.set(type_id, &kind.name, value, kind.damage);
}

impl Simulation {
    /// Canonical sparse order for snapshot validation and the shared hash.
    pub fn voxel_type_damage_entries(&self) -> impl Iterator<Item = (VoxelAnimTypeId, i32)> + '_ {
        self.voxel_type_damage.entries()
    }

    /// Validate serialized identity metadata against the incoming bound Rules.
    pub fn voxel_type_damage_identity_entries(
        &self,
    ) -> impl Iterator<Item = (VoxelAnimTypeId, &str, i32)> + '_ {
        self.voxel_type_damage.identity_entries()
    }

    /// Move current values back to the process Rules owner after the scene
    /// stops, before a later native read/reset. Exact stored family names
    /// identify these types across the authority transfer, not Rust handles.
    pub fn retire_voxel_type_damage(&mut self) -> Vec<(String, i32)> {
        self.voxel_type_damage.take()
    }
}

/// Original TAction43 PlayVoxelAnimAtWP6E2520, reached at6DECEF: the
/// shared signed waypoint/Ground/bridge coordinate, then constructor
/// 7493B0(VoxelAnimTypes[+90], coord, null owner); native returns true.
/// Invalid Rust input fails instead of taking the original unchecked
/// array read.
pub(crate) fn trigger_play_voxel_anim_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_index: i32,
    waypoint: i32,
) -> bool {
    let Some(type_id) = u32::try_from(type_index)
        .ok()
        .filter(|&index| (index as usize) < rules.voxel_anim_type_count())
        .map(VoxelAnimTypeId)
    else {
        return false;
    };
    let Some([x, y, z]) = trigger_waypoint_coord(session, resolved_terrain.as_ref(), waypoint)
    else {
        return false;
    };
    if let Err(error) = emit_debris_voxel(
        substrate,
        interner,
        terrain_objects,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain,
        smudge_grid,
        alpha_shapes,
        type_id,
        rules.voxel_anim_type(type_id),
        None,
        IVec3::new(x, y, z),
        true,
        &mut Vec::new(),
        rules,
    ) {
        log::warn!("trigger voxel anim {type_index} left the supported launch domain: {error}");
    }
    true
}

/// Phobos `VoxelAnimTypeExt::WakeAnim` (`WakeAnim=`, list) through
/// `AnimExt::CreateRandomAnim`: one `RandomRanged(0, len - 1)` pick over the
/// names that resolved to an `[AnimTypes]` entry, meteors included. An
/// authored list with no resolved entry keeps the stock `[General] Wake=` for
/// a non-meteor and plays nothing for a meteor, as `pWakeAnim.size() > 0`
/// decides in `HandleDebrisImpact`.
fn voxel_water_wake(
    interner: &mut StringInterner,
    rng: &mut SimRng,
    rules: &RuleSet,
    kind: &crate::rules::voxel_anim_type::VoxelAnimType,
) -> Option<InternedId> {
    if rules.phobos()
        && let Some(picked) =
            crate::sim::anim_class::pick_random_anim_type(interner, rng, rules, &kind.wake_anims)
    {
        return Some(picked);
    }
    if kind.is_meteor {
        return None;
    }
    let wake = rules.general.wake.name.as_str();
    if wake.is_empty() {
        return None;
    }
    Some(interner.intern(wake))
}

/// Phobos `VoxelAnimTypeExt::SplashAnims` with `SplashAnims.PickRandom=`.
/// `SplashAnims` is a `NullableVector`: an authored key replaces
/// `[CombatDamage] SplashList=` whole even when it is empty, while an absent
/// key keeps the fallback. The index is over the list's resolved names —
/// Phobos stores `AnimTypeClass*` and drops a name that never bound.
fn voxel_water_splash(
    interner: &mut StringInterner,
    rng: &mut SimRng,
    rules: &RuleSet,
    kind: &crate::rules::voxel_anim_type::VoxelAnimType,
) -> Option<InternedId> {
    if rules.phobos() {
        let list: &[String] = kind
            .splash_anims
            .as_deref()
            .unwrap_or(&rules.combat_damage.splash_list);
        let resolved = crate::sim::anim_class::resolved_anim_names(rules, list);
        let index = crate::sim::voxel_anim::pick_anim_index(
            resolved.len(),
            kind.splash_anims_pick_random,
            kind.is_meteor,
            rng,
        )?;
        return resolved.get(index).map(|name| interner.intern(name));
    }
    let stock = &rules.combat_damage.splash_list;
    let index = crate::sim::voxel_anim::pick_anim_index(stock.len(), false, kind.is_meteor, rng)?;
    stock.get(index).map(|name| interner.intern(name))
}

/// One AnimClass for a Voxel landing effect: with an owner house — and only
/// while Phobos' expiry replacement runs — the anim gets the same
/// `SetAnimOwnerHouseKind(..., false, true)` tail `spawn_owned_anim` installs
/// (`src/Ext/Anim/Body.cpp`); otherwise the stock unowned constructor runs.
#[allow(clippy::too_many_arguments)]
fn spawn_voxel_effect_anim(
    object_placement_scope: &ObjectPlacementScope,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: InternedId,
    coord: AnimWorldCoord,
    delay: u16,
    draw_flags: u32,
    owner_house: Option<InternedId>,
) {
    let scope_depth = object_placement_scope.depth();
    if let Some(owner_house) = owner_house.filter(|_| rules.phobos()) {
        crate::sim::anim_class::spawn_owned_anim(
            scope_depth,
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
            waves,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            type_name,
            coord,
            delay,
            draw_flags,
            owner_house,
            None,
            None,
        );
        return;
    }
    spawn_named_anim(
        scope_depth,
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
        waves,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        dirty_cells,
        alpha_shapes,
        rules,
        type_name,
        coord,
        delay,
        draw_flags,
        0,
    );
}

impl Simulation {
    /// One VoxelAnimClass::AI749F30 visit. Original gamemd: prefix749F67,
    /// expiry749FA2..74A6FC, flight74A7AB..949 and common UnInit74A700.
    /// The caller publishes the returned bridge notification.
    pub fn visit_voxel_anim(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, RuntimeOverlayError> {
        let Some(debris) = self.substrate.voxel_anims.get_mut(id) else {
            return Ok(false);
        };
        if !debris.lifecycle().object_alive() {
            return Ok(false);
        }
        let step = debris.begin_ai_visit();
        let type_id = debris.type_id();
        let mut context = UninitContext::new(rules).with_effects(effects);
        match step {
            VoxelAnimAiStep::Delete => {
                self.uninit_with_context(id, context);
                return Ok(false);
            }
            VoxelAnimAiStep::Expire => {
                // Native expiry always reaches UnInit (`0x0074A700`). Ore
                // VERA cannot place is the expiry's last step: log it, keep
                // the area damage's bridge notice and retire the piece.
                let changed = self.voxel_anim_expiry(id, rules, context.effects());
                self.uninit_with_context(id, context);
                return Ok(changed);
            }
            VoxelAnimAiStep::Flight => {}
        }

        // Trailer74A70E: the type's `TrailerAnim=` plays on the first flight
        // visit and then every `Trailer.SpawnDelay=` ticks. Phobos
        // (`src/Ext/VoxelAnim/Hooks.cpp`) keeps a per-piece `CDTimerClass`,
        // which YRpp defines as `TimerStruct<FrameTimer>` — time left is
        // `TimeLeft - (CurrentFrame - StartTime)`, so the timer expires with
        // no Process call and the restart arms the next one `delay` ticks
        // later. RESIDUAL: VERA derives that phase from the type's `Duration=`
        // and the piece's remaining ticks instead of a per-piece timer; with
        // retail rules no `[VoxelAnims]` entry authors `TrailerAnim=`, so this
        // only runs for modded types.
        // RESIDUAL: Trailer74A70E's distinct height conversion is not ported —
        // the spawn uses the shared anim coordinate.
        let trailer_spawn = {
            let kind = rules.voxel_anim_type(type_id);
            let delay = if rules.phobos() {
                kind.trailer_spawn_delay.max(1)
            } else {
                crate::rules::voxel_anim_type::DEFAULT_TRAILER_SPAWN_DELAY
            };
            let remaining = self.substrate.voxel_anims.get(id).unwrap().duration();
            let elapsed = kind.duration.wrapping_sub(remaining);
            elapsed > 0 && (elapsed - 1) % delay == 0
        };
        if trailer_spawn {
            let location = self.substrate.voxel_anims.get(id).unwrap().world_coord();
            let owner_house = self
                .substrate
                .voxel_anims
                .get(id)
                .and_then(|d| d.owner_house());
            let trailer = rules.voxel_anim_type(type_id).trailer_anim.as_deref();
            if let Some(trailer) = trailer {
                let type_name = self.interner.intern(trailer);
                // Phobos' hook is `GameCreate<AnimClass>(pAnimType,
                // pThis->Location, 1, 1)` plus `SetAnimOwnerHouseKind(...,
                // pThis->OwnerHouse, ...)`; stock 0x74A70E keeps delay0.
                let delay = if rules.phobos() { 1 } else { 0 };
                spawn_voxel_effect_anim(
                    &self.object_placement_scope,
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
                    &mut self.waves,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    type_name,
                    anim_coord(location),
                    delay,
                    0x600,
                    owner_house,
                );
            }
        }

        // Copy only the numeric body for the terrain query. The live object
        // and its old Location remain observable during all later callbacks.
        let mut body = self.substrate.voxel_anims.get(id).unwrap().bounce();
        let outcome = {
            let terrain = super::bounce_terrain::ResolvedBounceTerrain {
                occupancy: &self.substrate.occupancy,
                entities: &self.substrate.entities,
                interner: &self.interner,
                terrain: self.map.resolved_terrain.as_ref(),
                overlays: self.map.overlay_grid.as_ref(),
                rules,
            };
            body.update(&terrain)
        };
        //74A7B8..74A7D4: a meteor adds gravity back after Update.
        let outcome = outcome.and_then(|outcome| {
            if rules.voxel_anim_type(type_id).is_meteor {
                body.compensate_meteor_gravity()?;
            }
            Ok(outcome)
        });
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                log::warn!("voxel debris {id} left the supported bounce domain: {error}");
                self.uninit_with_context(id, context);
                return Ok(false);
            }
        };
        self.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .replace_bounce(body);

        let mut changed = false;
        match outcome {
            BounceOutcome::Falling => {}
            BounceOutcome::Stopped => {
                self.substrate
                    .voxel_anims
                    .get_mut(id)
                    .unwrap()
                    .stop_flight();
            }
            BounceOutcome::Bounced => {
                let old_location = self.substrate.voxel_anims.get(id).unwrap().world_coord();
                //74A7EF..829 selects Water from retained Object.Location,
                // not from the newly integrated Bounce position.
                if bounce_cell_is_water(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    old_location,
                    rules,
                ) {
                    self.substrate
                        .voxel_anims
                        .get_mut(id)
                        .unwrap()
                        .stop_flight();
                } else {
                    let kind = rules.voxel_anim_type(type_id);
                    if let Some(name) = kind.bounce_anim.as_deref() {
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
                            &mut self.waves,
                            &mut self.map.resolved_terrain,
                            &self.map.shared_cell_dummy,
                            &mut self.map.overlay_grid,
                            &mut self.map.smudge_grid,
                            &mut self.dirty_cells,
                            &mut self.alpha_shapes,
                            rules,
                            name,
                            anim_coord(old_location),
                            0,
                            0x600,
                            0,
                        );
                    }
                    // Tiberian Sun's BounceSound= at the same Location, with
                    // or without a BounceAnim=: Firestorm 2.0 VoxelAnimClass
                    // AI 0x0065EC59..0x0065EC86. gamemd has no such sound.
                    if let Some(sound) = kind.bounce_sound.as_deref() {
                        self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                            rules.sound_name(sound),
                            anim_coord(old_location),
                        ));
                    }
                    // VoxelAnimClass::AI 74A884..74A92E passes the Type's
                    // Damage by address even with a null Warhead. The stock
                    // TIRE can hit a CanC4=no building at its exact Location.
                    // Ares 1005D659..1005D680 requires a warhead and nonzero
                    // damage, and passes a separate copy to each receiver.
                    let source = if rules.ares() {
                        let damage = voxel_type_damage(&self.voxel_type_damage, type_id, rules);
                        (kind.damage_radius >= 0 && damage != 0 && kind.warhead.is_some())
                            .then_some(BounceContactDamage::AresVoxel(damage))
                    } else {
                        Some(BounceContactDamage::VoxelType(type_id))
                    };
                    if let Some(source) = source {
                        let warhead = kind
                            .warhead
                            .as_deref()
                            .map(|name| self.interner.intern(name));
                        changed |= self.apply_bounce_contact_damage(
                            body.position_leptons(),
                            kind.damage_radius,
                            source,
                            warhead,
                            rules,
                            effects,
                        );
                    }
                }
            }
        }
        //74A949 has no Alive gate after its synchronous receiver walk.
        // A retained, now-dead body still receives this last Location write.
        if let Some(debris) = self.substrate.voxel_anims.get_mut(id) {
            debris.finish_flight();
        }
        Ok(changed)
    }

    /// Natural Voxel expiry749FA2..74A6FC. The land/deck query reads the
    /// retained Location; the dry Anim, area, light, children and ore read
    /// Bounce coords. A water landing below the deck ends at its splash.
    fn voxel_anim_expiry(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let debris = self.substrate.voxel_anims.get(id).unwrap();
        let type_id = debris.type_id();
        let location = debris.world_coord();
        let impact = debris.bounce().position_leptons();
        let kind = rules.voxel_anim_type(type_id);
        let water = bounce_cell_is_water(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            location,
            rules,
        );
        let above = location.z
            >= bounce_landing_deck_z(
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                location,
            );
        // The landing effects' owner: Phobos hands `pThis->OwnerHouse` to
        // `SetAnimOwnerHouseKind` for every anim `HandleDebrisImpact`
        // constructs.
        let owner_house = self
            .substrate
            .voxel_anims
            .get(id)
            .and_then(|d| d.owner_house());
        if water && !above && !(rules.phobos() && kind.explode_on_water) {
            if rules.phobos() {
                // `AnimExt::HandleDebrisImpact` water branch: the wake (custom
                // list or the stock one, never for a meteor without a list)
                // then the splash, both at the retained `Location` with no
                // height adjustment. `Warhead.Detonate=` never applies here.
                if let Some(wake) =
                    voxel_water_wake(&mut self.interner, &mut self.scenario_rng, rules, kind)
                {
                    spawn_voxel_effect_anim(
                        &self.object_placement_scope,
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
                        &mut self.waves,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        wake,
                        anim_coord(location),
                        0,
                        0x600,
                        owner_house,
                    );
                }
                if let Some(splash) =
                    voxel_water_splash(&mut self.interner, &mut self.scenario_rng, rules, kind)
                {
                    spawn_voxel_effect_anim(
                        &self.object_placement_scope,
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
                        &mut self.waves,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        splash,
                        anim_coord(location),
                        0,
                        0x600,
                        owner_house,
                    );
                }
                return false;
            }
            let splash =
                voxel_water_splash(&mut self.interner, &mut self.scenario_rng, rules, kind);
            if kind.is_meteor {
                //74A035..099: the last SplashList entry at Location+5.
                if let Some(splash) = splash {
                    spawn_voxel_effect_anim(
                        &self.object_placement_scope,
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
                        &mut self.waves,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        splash,
                        AnimWorldCoord {
                            z: location.z.wrapping_add(5),
                            ..anim_coord(location)
                        },
                        0,
                        0x600,
                        owner_house,
                    );
                }
                return false;
            }
            // Phobos `WakeAnim=` defaults to `[General] Wake=`; a list picks
            // one entry at random.
            let Some(wake) =
                voxel_water_wake(&mut self.interner, &mut self.scenario_rng, rules, kind)
            else {
                return false;
            };
            spawn_voxel_effect_anim(
                &self.object_placement_scope,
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
                &mut self.waves,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                wake,
                anim_coord(location),
                0,
                0x600,
                owner_house,
            );
            if let Some(splash) = splash {
                spawn_voxel_effect_anim(
                    &self.object_placement_scope,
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
                    &mut self.waves,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    splash,
                    AnimWorldCoord {
                        z: location.z.wrapping_add(10),
                        ..anim_coord(location)
                    },
                    0,
                    0x600,
                    owner_house,
                );
            }
            return false;
        }
        // Expiry74A13E..225: the ExpireAnim, its area, then the area's light.
        let changed = if rules.phobos() {
            // Phobos `AnimExt::HandleDebrisImpact` dry branch: the warhead
            // first — released whole through `Warhead.Detonate=`, which does
            // not require `Bright=yes`, or as plain area damage plus flash —
            // then the ExpireAnim, both at the retained `Location`. The damage
            // is dealt for the piece's owner house.
            let warhead = kind.warhead.as_deref().and_then(|name| rules.warhead(name));
            let changed = match warhead {
                Some(warhead) => {
                    let warhead_ref = self.interner.intern(&warhead.id);
                    let damage = voxel_type_damage(&self.voxel_type_damage, type_id, rules);
                    let area = VoxelExpireArea {
                        coord: ProjectileCoord::new(location.x, location.y, location.z),
                        damage,
                        warhead,
                        warhead_ref,
                    };
                    if kind.warhead_detonate {
                        let detonation = crate::sim::projectile::ProjectileDetonation {
                            projectile_id: 0,
                            source_id: RAD_NO_ATTACKER,
                            target: crate::sim::projectile::ProjectileTarget::None,
                            impact: area.coord,
                            payload: crate::sim::projectile::ProjectilePayload::new(
                                area.damage,
                                area.warhead_ref,
                                None,
                                area.warhead.bright,
                            ),
                            reason: crate::sim::projectile::ProjectileDetonationReason::CritWarhead,
                        };
                        self.commit_attach_effect_detonations(
                            &[detonation],
                            rules,
                            Some(rules.overlay_registry()),
                            effects,
                        )
                    } else {
                        let changed = world_receiver::apply_area_damage(
                            self,
                            rules,
                            Some(rules.overlay_registry()),
                            area.coord,
                            area.damage,
                            area.warhead,
                            true,
                            (RAD_NO_ATTACKER, owner_house, area.warhead_ref),
                            effects,
                        )
                        .bridge_state_changed;
                        voxel_anim_expire_light(
                            &self.voxel_type_damage,
                            &mut self.combat_light_requests,
                            type_id,
                            area,
                            rules,
                        );
                        changed
                    }
                }
                None => false,
            };
            if let Some(expire) = kind.expire_anim.as_deref() {
                let expire_id = self.interner.intern(expire);
                spawn_voxel_effect_anim(
                    &self.object_placement_scope,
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
                    &mut self.waves,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    expire_id,
                    anim_coord(location),
                    0,
                    0x2600,
                    owner_house,
                );
            }
            changed
        } else {
            match voxel_anim_expire_anim(
                &mut self.substrate,
                &mut self.interner,
                &self.voxel_type_damage,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                type_id,
                impact,
                rules,
            ) {
                Some(area) => {
                    let changed = world_receiver::apply_area_damage(
                        self,
                        rules,
                        Some(rules.overlay_registry()),
                        area.coord,
                        area.damage,
                        area.warhead,
                        true,
                        (RAD_NO_ATTACKER, None, area.warhead_ref),
                        effects,
                    )
                    .bridge_state_changed;
                    voxel_anim_expire_light(
                        &self.voxel_type_damage,
                        &mut self.combat_light_requests,
                        type_id,
                        area,
                        rules,
                    );
                    changed
                }
                None => false,
            }
        };
        // Tiberian Sun's ExpireSound= at the retained Location on every dry
        // expiry, with or without an ExpireAnim=: Firestorm 2.0 VoxelAnimClass
        // AI 0x0065E482..0x0065E4AF. gamemd has no such sound.
        if let Some(sound) = kind.expire_sound.as_deref() {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                anim_coord(location),
            ));
        }
        let mut ore = Ok(());
        if kind.is_meteor {
            //74A288..301: two RandomRanged(0, SpawnCount) draws, then that
            // many children at the Bounce coords, each admitted before the
            // next. A Spawns name outside [VoxelAnims] still draws, but
            // constructs nothing: native would allocate a default Type.
            if let Some(child) = kind.spawns.as_deref().filter(|_| kind.spawn_count > 0) {
                let first = self
                    .scenario_rng
                    .next_range_i32_inclusive(0, kind.spawn_count);
                let second = self
                    .scenario_rng
                    .next_range_i32_inclusive(0, kind.spawn_count);
                if let Some(child_id) = rules.voxel_anim_type_id_by_name(child) {
                    for _ in 0..first.wrapping_add(second) {
                        if let Err(error) = emit_debris_voxel(
                            &mut self.substrate,
                            &self.interner,
                            &mut self.terrain_objects,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.lifecycle_test_events,
                            &mut self.projectiles,
                            &mut self.waves,
                            &self.map.resolved_terrain,
                            self.map.smudge_grid.as_ref(),
                            &mut self.alpha_shapes,
                            child_id,
                            rules.voxel_anim_type(child_id),
                            None,
                            impact,
                            true,
                            &mut Vec::new(),
                            rules,
                        ) {
                            log::warn!("meteor child {child} left the launch domain: {error}");
                            break;
                        }
                    }
                }
            }
            // Firestorm's meteor craters (Firestorm 2.0 0x65E58D), VERA's
            // terrain deformation.
            if !above {
                dig_meteor_craters(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.terrain_objects,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    impact,
                    rules,
                    effects,
                );
            }
            //74A303..572: ore in the eight neighbours of the impact cell,
            // AdjacentCell89F688 order, never the impact cell itself; each
            // looked up through GetCell5657A0.
            if kind.is_tiberium && !above {
                let ring = crate::sim::tiberium::ADJACENT_OFFSETS.map(|(dx, dy)| {
                    (
                        (impact.x / 256).wrapping_add(dx) as u16,
                        (impact.y / 256).wrapping_add(dy) as u16,
                    )
                });
                ore = voxel_anim_place_tiberium(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.load_objects,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    &ring,
                );
            }
        } else if kind.is_tiberium
            && !above
            && let Some(cell) = Self::map_coord_cell(&self.map.resolved_terrain, impact.x, impact.y)
        {
            //74A5B6..6F7: ore in the impact cell (565730).
            ore = voxel_anim_place_tiberium(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.load_objects,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &mut self.waves,
                &self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                &[cell],
            );
        }
        if let Err(error) = ore {
            log::warn!("voxel debris {id} expired without placing its ore: {error}");
        }
        changed
    }
}

/// Expiry74A13E..225 up to its area: without ExpireAnim, no anim, area or
/// light. The ExpireAnim plays at the Bounce coords `impact`; with a
/// Warhead, answers the area there for the shared Type damage, which the
/// caller ([`Simulation::voxel_anim_expiry`]) applies, then lights
/// ([`voxel_anim_expire_light`]).
#[must_use = "apply_area_damage the area, then voxel_anim_expire_light"]
fn voxel_anim_expire_anim<'r>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    voxel_type_damage_owner: &VoxelTypeDamage,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    type_id: VoxelAnimTypeId,
    impact: IVec3,
    rules: &'r RuleSet,
) -> Option<VoxelExpireArea<'r>> {
    let kind = rules.voxel_anim_type(type_id);
    let expire = kind.expire_anim.as_deref()?;
    spawn_named_anim(
        object_placement_scope.depth(),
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
        waves,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        dirty_cells,
        alpha_shapes,
        rules,
        expire,
        anim_coord(impact),
        0,
        0x2600,
        -30,
    );
    let warhead = kind
        .warhead
        .as_deref()
        .and_then(|name| rules.warhead(name))?;
    let warhead_ref = interner.intern(&warhead.id);
    let coord = ProjectileCoord::new(impact.x, impact.y, impact.z);
    let damage = voxel_type_damage(voxel_type_damage_owner, type_id, rules);
    Some(VoxelExpireArea {
        coord,
        damage,
        warhead,
        warhead_ref,
    })
}

/// Expiry's light after its `area`: an Impact light at the area's
/// coordinate for the Type's damage as the area left it.
fn voxel_anim_expire_light(
    voxel_type_damage_owner: &VoxelTypeDamage,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    type_id: VoxelAnimTypeId,
    area: VoxelExpireArea<'_>,
    rules: &RuleSet,
) {
    //74A1F6..225 reloads the shared Type value after the nested area.
    let damage = voxel_type_damage(voxel_type_damage_owner, type_id, rules);
    combat_light_requests.emit(CombatLightRequest::Impact {
        target_id: None,
        damage,
        warhead_ref: area.warhead_ref,
        coord: area.coord,
        force_create: false,
        flags: 0,
    });
}

/// The area an expiry with an ExpireAnim and a Warhead owes at the Bounce
/// coords ([`voxel_anim_expire_anim`]).
#[derive(Clone, Copy)]
struct VoxelExpireArea<'r> {
    coord: ProjectileCoord,
    damage: i32,
    warhead: &'r crate::rules::warhead_type::WarheadType,
    warhead_ref: InternedId,
}

/// Expiry ore74A385..566 (meteor ring) / 74A5F0..6F7 (ordinary): an
/// inline copy of PlaceTiberium487190's new-cell arm with amount 0
/// ([`crate::sim::tiberium::place_new_tiberium`]), for the Tiberium of
/// overlay 0x7F (OverlayToTiberiumIndex5FDD20; TIB2_01, Vinifera, in
/// retail). The ring dirties one union rectangle and the ordinary arm
/// none; both mark radar per cell. When overlay 0x7F is not Tiberium,
/// native reads Tiberiums[-1]; VERA places nothing there.
fn voxel_anim_place_tiberium(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cells: &[(u16, u16)],
) -> Result<(), RuntimeOverlayError> {
    use crate::sim::tiberium::{NewTiberiumAdmission, TiberiumPlacementObjectContext};

    let registry = rules.overlay_registry();
    let mut placed = Vec::new();
    for &requested in cells {
        // VoxelAI74A38C..74A3A2 /74A5ED..74A602 first admits this
        // cell, then classifies literal Overlay127. A blocked landing
        // must not dereference an otherwise unused null Tiberium image.
        let admitted = {
            let (Some(terrain), Some(grid)) =
                (map.resolved_terrain.as_ref(), map.overlay_grid.as_ref())
            else {
                return Ok(());
            };
            let objects = TiberiumPlacementObjectContext::new(
                &substrate.entities,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                rules,
                &*interner,
                terrain_objects.cell_index(),
            );
            crate::sim::tiberium::admit_new_tiberium_target(
                grid,
                terrain_objects.spawning_cells(),
                NewTiberiumAdmission::runtime(terrain, objects),
                requested,
            )
        };
        let Some(cell) = admitted else {
            continue;
        };
        let Some(type_id) = registry.tiberium_type_for_overlay(&rules.tiberium_types, 0x7F)? else {
            continue;
        };
        if let Some(placement) = crate::sim::tiberium::place_new_tiberium(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            registry,
            cell,
            type_id,
            0,
        )? {
            placed.push(placement.cell());
        }
    }
    // Ordinary ore keeps the existing batch Recalc policy. The shared
    // constructor has already completed each lifecycle and special Mark
    // callback, including nested CellAnim/Start, before the next cell.
    if !placed.is_empty() {
        publish_tiberium_cells(
            playfield_bounds,
            &substrate.entities,
            &*interner,
            object_placement_scope_depth,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            &mut map.resolved_terrain,
            map.bridge_state.as_ref(),
            &mut map.overlay_grid,
            &mut *dirty_cells,
            rules,
            registry,
            &placed,
        );
    }
    Ok(())
}

impl Simulation {
    /// Anim4239D3..23A88 / Voxel74A884..929: select the live ground-list
    /// head, test wrapping Manhattan XY radius, dispatch one concrete
    /// receiver, then read Object.Next after all synchronous callbacks.
    pub(crate) fn apply_bounce_contact_damage(
        &mut self,
        position: IVec3,
        radius: i32,
        source: BounceContactDamage,
        warhead_ref: Option<InternedId>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(cell) = Self::map_coord_cell(&self.map.resolved_terrain, position.x, position.y)
        else {
            return false;
        };
        let mut current = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            MovementLayer::Ground,
        )
        .next();
        let mut changed = false;
        while let Some(target) = current {
            // Only Ares' walk (`AresVoxel`) reads the successor first.
            let ares_next = matches!(source, BounceContactDamage::AresVoxel(_)).then(|| {
                next_cell_object(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    target,
                )
            });
            let center = match target {
                CellObjectMember::Entity(id) => {
                    self.substrate.entities.get(id).map(|entity| match source {
                        BounceContactDamage::Anim(_) => object_center_xy(entity),
                        BounceContactDamage::VoxelType(_) => position_world_xy(&entity.position),
                        BounceContactDamage::AresVoxel(_) => position_world_xy(&entity.position),
                    })
                }
                CellObjectMember::Terrain(id) => self.terrain_objects.get(id).map(|tree| {
                    let coord = tree.world_coord();
                    [coord.x, coord.y]
                }),
            };
            if let Some([x, y]) = center {
                let distance = position
                    .x
                    .wrapping_sub(x)
                    .wrapping_abs()
                    .wrapping_add(position.y.wrapping_sub(y).wrapping_abs());
                if distance <= radius {
                    let warhead_ref = warhead_ref.unwrap_or_else(|| self.interner.intern(""));
                    let distance_leptons = crate::util::native_x87::adjust_for_z_standard(distance);
                    let (damage, writeback) = match source {
                        BounceContactDamage::Anim(value) => (value, None),
                        BounceContactDamage::VoxelType(id) => (
                            voxel_type_damage(&self.voxel_type_damage, id, rules),
                            Some(DamageWriteback::VoxelType(id)),
                        ),
                        BounceContactDamage::AresVoxel(value) => (value, None),
                    };
                    let receipt = match target {
                        CellObjectMember::Entity(id) => self.commit_direct_damage_receiver(
                            rules,
                            Some(rules.overlay_registry()),
                            EntityDamageEvent::direct_receiver(
                                id,
                                damage,
                                distance_leptons,
                                RAD_NO_ATTACKER,
                                None,
                                warhead_ref,
                                ReceiverCallFlags {
                                    ignore_defenses: false,
                                    arg6: false,
                                },
                            )
                            .with_damage_writeback(writeback),
                            effects,
                        ),
                        CellObjectMember::Terrain(id) => {
                            let tree = self.terrain_objects.get(id).unwrap();
                            let event = TerrainDamageEvent {
                                stable_id: id,
                                rx: tree.cell().0,
                                ry: tree.cell().1,
                                damage,
                                distance_leptons,
                                warhead_ref,
                                near_center_ic_isolation_eligible: false,
                                damage_writeback: writeback,
                            };
                            self.commit_direct_terrain_damage_receiver(
                                rules,
                                Some(rules.overlay_registry()),
                                event,
                                false,
                                effects,
                            )
                        }
                    };
                    changed |= receipt.bridge_state_changed;
                }
            }
            if let Some(next) = ares_next {
                current = next;
                continue;
            }
            current = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                target,
            );
        }
        changed
    }
}

fn anim_coord(coord: IVec3) -> AnimWorldCoord {
    AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}
