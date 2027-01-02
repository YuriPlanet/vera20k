//! An anim's life after construction: destruction and scalar deletion, owner
//! attachment and detach, display layer and coordinates, pointer expiry, and
//! the substrate-owned mutations of an anim's retained fields.

use super::object::{AnimViewerHidden, anim_owner_world_coords};
use super::{AnimId, AnimObject, AnimWorldCoord, anim_world_coords, is_local_anim_id};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::building_art::building_anim_pointer_expired;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_fire::terrain_finish_fire_death;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::conceal_anim;
use crate::sim::world::delete_anim_alpha_shape;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::notify_anim_pointer_expired;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::NativeF64Bits;

pub(crate) fn destroy_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    rules: &RuleSet,
) {
    destroy_anim_with_context(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
}

impl Simulation {
    /// [`destroy_anim_with_context`] on the world's owners, for callers that hold the world.
    pub fn destroy_anim_with_context(&mut self, id: AnimId, rules: &RuleSet) {
        destroy_anim_with_context(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            rules,
        )
    }

    /// [`scalar_delete_anim`] on the world's owners, for a synchronous
    /// `UnInit` a shield's `KillAnim` reaches.
    pub(crate) fn scalar_delete_anim(&mut self, id: AnimId) {
        scalar_delete_anim(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.expiry_listeners,
            &mut self.alpha_shapes,
            id,
        );
    }
}

/// Fast retirement for pure presentation local animations that have no shared
/// holders, slots, terrain owners, or Ares alpha lights. Returns `true` when
/// handled (including already-queued or missing local ids).
pub(super) fn try_destroy_presentation_anim(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
    mark_completed: bool,
) -> bool {
    if !is_local_anim_id(id) {
        return false;
    }
    if substrate.anims.local_delete_queued(id) {
        return true;
    }
    let Some(anim) = substrate.anims.get(id) else {
        return true;
    };
    if !anim.is_presentation()
        || anim.owner_terrain.is_some()
        || anim.attached_bullet.is_some()
        || anim.building_link.is_some()
        || substrate.logic.contains(id)
        || (rules.ares()
            && interner
                .anim_type_config(anim.type_id, rules)
                .is_some_and(|config| !config.alpha_image.is_empty()))
    {
        return false;
    }
    let world = if anim.owner_entity.is_some() {
        anim_world_coords(anim, &substrate.entities, resolved_terrain)
    } else {
        anim.world_coord
    };
    let stop_sound = (!anim.no_effects()).then_some(anim.stop_sound_id).flatten();
    let detached = anim.owner_entity.map(|_| {
        (
            world,
            anim.display
                .marked_on_map
                .then(|| substrate.display.unshared_order()),
        )
    });
    substrate
        .anims
        .retire_presentation(id, detached, mark_completed);
    sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
    if let Some(stop_sound_id) = stop_sound {
        sounds.emit(SimSoundEvent::AnimationStopped {
            anim_id: id,
            stop_sound_id: Some(stop_sound_id),
            world,
        });
    }
    true
}

pub fn destroy_anim_with_context(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    rules: &RuleSet,
) {
    if is_local_anim_id(id) {
        if try_destroy_presentation_anim(
            substrate,
            interner,
            sounds,
            resolved_terrain.as_ref(),
            id,
            rules,
            false,
        ) {
            return;
        }
    } else if substrate.pending_delete.contains_object(&id) {
        return;
    }
    // `AnimClass::GetCoords @ 0x00422BE0` — the sound plays at the anim's
    // resolved world position, not its owner-relative stored delta.
    let Some(world) = anim_absolute_coord(
        &substrate.entities,
        &substrate.anims,
        resolved_terrain.as_ref(),
        id,
    ) else {
        return;
    };
    let Some(stop_sound) = substrate
        .anims
        .get(id)
        .map(|anim| (!anim.no_effects()).then_some(anim.stop_sound_id).flatten())
    else {
        return;
    };
    // UnInit4255C3 calls owner+60 before SetOwner(NULL)4255CA. Keep
    // the shared attachment flag and every matching owner link in that
    // operation, including the ordinary non-Building path.
    detach_anim_from_owner(
        &mut *substrate,
        &*interner,
        &mut *terrain_objects,
        resolved_terrain.as_ref(),
        id,
        rules,
    );
    // Phobos `AnimClass` destructor owns the inline particle system created
    // for `AttachedSystem=`; destruction deletes it with the anim.
    if let Some(system_id) = substrate
        .anims
        .get(id)
        .and_then(|anim| anim.attached_system)
    {
        if let Some(system) = substrate.particle_systems.get_mut(system_id) {
            system.detach_anim_owner();
        }
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.attached_system = None;
        }
        substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Teardown(
                crate::sim::world::Teardown::DeleteParticleSystem { id: system_id },
            ));
    }
    if let Some(anim) = substrate.anims.get_mut(id) {
        anim.start_sound_active = false;
    }
    // Original4255B0..425628 never writes19B; ObjectUnInit5F6625 clears
    // ObjectAlive after expiry/Limbo, then queues this physical object.
    // Executed MGUN/PIFF retirement receipts retain inactive0 while
    // removing Logic/Display and adding deferred deletion:
    // tools/spatial_oracle/anytown_damage/foot_missions.json,
    // ground_emission_receipt.
    // UnInit4255D5 calls Release406060, leaving a one-shot Report
    // playing; StopAndClear405D40 would cut it off. Original execution:
    // tools/rules_oracle/bridge_child_sound.{py,json,md}.
    sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
    if let Some(stop_sound_id) = stop_sound {
        // Native425618 plays StopSound after releasing the Report. The
        // preceding release removes this owner's handle, so the existing
        // stop/play consumer cannot interrupt the released Report.
        sounds.emit(SimSoundEvent::AnimationStopped {
            anim_id: id,
            stop_sound_id: Some(stop_sound_id),
            world,
        });
    }
    // Object::UnInit5F6616 broadcasts the Anim's expiry before Limbo;
    // Building44EA1A..44EA4F clears its matching damage-fire slot or
    // runs the building-slot transition before this Anim leaves Logic.
    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    substrate.clear_damage_fire_anim_reference(id);
    building_anim_pointer_expired(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    // Limbo5F4D30→DetachAll5F4D61 announces again. The first callback
    // normally removed the reverse index; preserve the second visit for
    // native dead-building gates that retained the matched slot. Both
    // notifications precede Display5F4D79 and Logic5F4DD3 removal.
    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    building_anim_pointer_expired(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    conceal_anim(substrate, terrain_objects, id);
    // VERA-only: a local anim waits for the drain outside the shared,
    // hashed queue gamemd puts it in.
    if is_local_anim_id(id) {
        substrate.anims.queue_local_delete(id);
    } else {
        substrate.pending_delete.queue_object(id);
    }
}

/// Building451A2C, ClearAnimSlot451E40 and Infantry5185C3 use scalar
/// deletion: the old object is gone before the caller continues. Keep this
/// separate from an animation's ordinary deferred Destroy operation.
pub(crate) fn scalar_delete_anim(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    expiry_listeners: &mut ExpiryListeners,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
) {
    // Anim VT7E3354+20 ->426590 ->4228E0 releases sound handles but
    // never reaches UnInit4255B0 or its StopSound playback. The slot was
    // cleared by the caller before these synchronous destructor effects.
    let sound_active = substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.start_sound_active);
    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    substrate.clear_damage_fire_anim_reference(id);
    substrate.release_last_anim_owner_flag(id);
    substrate.release_anim_owner_reference(id);
    substrate.clear_building_anim_reference(id);
    if sound_active {
        sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
    }
    conceal_anim(substrate, terrain_objects, id);
    substrate.pending_delete.remove_object(id);
    // Scalar slot deletion451A2C ends its inherited FoggedOut199 flag;
    // the immutable FoggedObject record does not retain this Anim pointer.
    fog.forget_fogged_live_object(id);
    delete_anim_alpha_shape(&mut *alpha_shapes, id);
    substrate.anims.remove(id);
}

/// AnimClass::SetOwnerObject424B50. Normal detach preserves absolute
/// coordinates and gates Remove/Submit on the entry Object+74 mark. Attach
/// always removes, stores owner-relative coordinates, then submits Ground.
/// The owner+17C callback is a bare RET5F43C0 for supported Techno owners.
/// Last detach clears Object+84; every attach sets it before publishing CC.
pub(crate) fn set_anim_owner_object(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    new_owner: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let Some(anim) = substrate.anims.get(id) else {
        return false;
    };
    let marked = anim.display.marked_on_map;
    let anim_type_id = anim.type_id;
    // Phobos `AnimTypeExt::AttachedAnimPosition`. The behavior is active only
    // while Phobos runs; the ART keys themselves are read in every build.
    let attached_position = if rules.phobos() {
        interner.anim_type_config(anim_type_id, rules).map_or(
            crate::rules::art_data::AttachedAnimPosition::Default,
            |config| config.phobos_attached_anim_position,
        )
    } else {
        crate::rules::art_data::AttachedAnimPosition::Default
    };
    // A terrain owner (Ares terrain fire): the same detach, whose
    // last-anim callback is TerrainClass vt+0x17C, Finish_Fire_Death
    // (`0x00424BB0`). Its stored coordinate is already absolute.
    let owner_terrain = anim.owner_terrain;
    if let Some(terrain) = owner_terrain {
        if marked {
            substrate.display.remove(id);
        }
        let last = !substrate.anims.another_owned_by_terrain(id, terrain);
        if last {
            terrain_finish_fire_death(terrain_objects, terrain);
        }
        substrate.anims.set_owner_terrain(id, None);
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.phobos_attached_position = crate::rules::art_data::AttachedAnimPosition::Default;
        }
        if marked {
            submit_anim_display(substrate, interner, resolved_terrain, id, rules);
        }
    }
    let Some(anim) = substrate.anims.get(id) else {
        return false;
    };
    if anim.owner_entity.is_some() {
        if marked {
            substrate.display.remove(id);
        }
        substrate.release_last_anim_owner_flag(id);
        let absolute =
            anim_absolute_coord(&substrate.entities, &substrate.anims, resolved_terrain, id)
                .expect("live Anim");
        substrate.anims.set_owner_entity(id, None);
        let anim = substrate.anims.get_mut(id).expect("live Anim");
        anim.world_coord = absolute;
        anim.owner_dead_on_attach = false;
        anim.phobos_attached_position = crate::rules::art_data::AttachedAnimPosition::Default;
        if marked {
            submit_anim_display(substrate, interner, resolved_terrain, id, rules);
        }
    }
    if let Some(owner_id) = new_owner {
        let Some(owner_coord) = anim_owner_coords(
            &substrate.entities,
            &*terrain_objects,
            resolved_terrain,
            owner_id,
        ) else {
            return false;
        };
        if !substrate.entities.contains(owner_id) {
            // A terrain owner: attach without the coordinate conversion
            // (see `AnimObject::owner_terrain`) or the Object+84 flag,
            // which no terrain reader asks. Phobos's hook zeroes Location
            // for Center/Ground; a terrain is static, so storing the
            // equivalent absolute coordinate keeps GetCoords identical.
            substrate.display.remove(id);
            substrate.anims.set_owner_terrain(id, Some(owner_id));
            if let Some(anim) = substrate.anims.get_mut(id) {
                anim.phobos_attached_position = attached_position;
                if attached_position != crate::rules::art_data::AttachedAnimPosition::Default {
                    anim.world_coord = if attached_position
                        == crate::rules::art_data::AttachedAnimPosition::Ground
                    {
                        AnimWorldCoord {
                            x: owner_coord.x,
                            y: owner_coord.y,
                            z: super::object::phobos_attached_ground_z(
                                resolved_terrain,
                                owner_coord.x,
                                owner_coord.y,
                            ),
                        }
                    } else {
                        owner_coord
                    };
                }
            }
            submit_anim_display(substrate, interner, resolved_terrain, id, rules);
            return true;
        }
        substrate.display.remove(id);
        // A presentation anim leaves the owner's flag alone
        // (`AnimConstructorInput::Presentation`).
        let presentation = substrate
            .anims
            .get(id)
            .is_some_and(AnimObject::is_presentation);
        if !presentation {
            substrate
                .entities
                .get_mut(owner_id)
                .expect("the resolved Anim owner remains stored")
                .set_attached_anim_flag(true);
        }
        let owner_dead_on_attach = presentation && !substrate.entities.is_object_alive(owner_id);
        let anim = substrate.anims.get_mut(id).expect("live Anim");
        anim.world_coord =
            if attached_position == crate::rules::art_data::AttachedAnimPosition::Default {
                AnimWorldCoord {
                    x: anim.world_coord.x.wrapping_sub(owner_coord.x),
                    y: anim.world_coord.y.wrapping_sub(owner_coord.y),
                    z: anim.world_coord.z.wrapping_sub(owner_coord.z),
                }
            } else {
                // Phobos 0x424C3D hook: `SetLocation(CoordStruct::Empty)` skips
                // the stock owner-coordinate subtraction.
                AnimWorldCoord { x: 0, y: 0, z: 0 }
            };
        anim.owner_dead_on_attach = owner_dead_on_attach;
        anim.phobos_attached_position = attached_position;
        substrate.anims.set_owner_entity(id, Some(owner_id));
        submit_anim_display(substrate, interner, resolved_terrain, id, rules);
    }
    true
}

/// Anim GetLayer424CB0: attached -> Ground; missing type -> Air; otherwise
/// the current type's layer. Phobos's 0x424CB0 hook overrides the attached
/// case when `Layer.UseObjectLayer=` is set: `yes` follows the parent's
/// current layer, `no` uses the animation type's own `Layer=`.
pub(crate) fn submit_anim_display(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) {
    // A presentation anim keeps the layer it draws in instead of a slot.
    if substrate
        .anims
        .get(id)
        .is_some_and(AnimObject::is_presentation)
    {
        let layer = anim_display_layer(
            &substrate.anims,
            &substrate.entities,
            interner,
            terrain,
            id,
            rules,
        );
        // Keep the earlier placement while the resolved layer is unchanged.
        if substrate
            .anims
            .get(id)
            .is_some_and(|anim| anim.presentation == Some(layer))
        {
            return;
        }
        let order = substrate.display.unshared_order();
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.presentation = Some(layer);
            anim.presentation_order = order;
        }
        return;
    }
    let layer = anim_display_layer(
        &substrate.anims,
        &substrate.entities,
        interner,
        terrain,
        id,
        rules,
    );
    substrate.display.submit_if_layer_changed(id, layer);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn anim_display_layer(
        &self,
        id: AnimId,
        rules: &RuleSet,
    ) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        anim_display_layer(
            &self.substrate.anims,
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        )
    }
}

pub(crate) fn anim_display_layer(
    anims: &AnimStore,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) -> Option<crate::sim::world::display_layers::DisplayLayer> {
    use crate::rules::art_data::AnimLayer;
    use crate::sim::world::display_layers::DisplayLayer;
    let anim = anims.get(id)?;
    let config = interner.anim_type_config(anim.type_id, rules);
    let type_layer = |config: Option<&crate::rules::art_data::AnimTypeRuntimeConfig>| match config
        .map(|config| config.layer)
    {
        None => Some(DisplayLayer::AIR),
        Some(AnimLayer::Ground) => Some(DisplayLayer::GROUND),
        Some(AnimLayer::Top) => Some(DisplayLayer::TOP),
        Some(AnimLayer::Other(index)) => {
            u8::try_from(index).ok().and_then(DisplayLayer::from_index)
        }
    };
    let attached = anim.owner_entity.is_some() || anim.owner_terrain.is_some();
    if attached {
        if rules.phobos()
            && let Some(use_object_layer) =
                config.and_then(|config| config.phobos_layer_use_object_layer)
        {
            if use_object_layer {
                if let Some(owner_id) = anim.owner_entity {
                    if let Some((owner, status)) = entities.get_with_status(owner_id) {
                        return Some(crate::sim::world::entity_layer(
                            owner,
                            status,
                            terrain,
                            Some((rules, interner)),
                        ));
                    }
                    // Dangling owners cannot exist in native; fall back to the
                    // animation type's own layer instead of panicking.
                    return type_layer(config);
                }
                // TerrainClass::InWhichLayer is always Ground.
                if anim.owner_terrain.is_some() {
                    return Some(DisplayLayer::GROUND);
                }
            } else {
                return type_layer(config);
            }
        }
        return Some(DisplayLayer::GROUND);
    }
    type_layer(config)
}

impl Simulation {
    /// gamemd-derived: `AnimClass::GetCoords @ 0x00422BE0` — with an owner at
    /// `Anim+0xCC` it returns `stored + owner->GetCoords()`, otherwise the
    /// stored coordinate unchanged. This is the only correct way to read an
    /// anim's world position: [`AnimObject::world_coord`] is owner-relative
    /// whenever `owner_entity` is set, exactly as native stores it.
    ///
    /// Returns `None` only when the anim does not exist.
    ///
    /// VERA-internal, gamemd equivalent UNREACHABLE: an anim naming an owner
    /// the store no longer holds is treated as unattached, so the stored
    /// coordinate is returned as-is. Native cannot produce that state —
    /// `AnimClass::Detach @ 0x00425150` runs from the owner's own uninit, via
    /// `ObjectClass::Detach_From_All_Lists`, before the pointer can dangle, and
    /// this engine mirrors it in `anim_pointer_expired`. The fallback
    /// exists so every caller agrees on one behaviour instead of one panicking
    /// and another silently dropping the anim; treating a dangling owner as no
    /// owner is also the only reading under which the stored coordinate means
    /// anything.
    pub fn anim_absolute_coord(&self, id: AnimId) -> Option<AnimWorldCoord> {
        anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
            id,
        )
    }
}

/// gamemd-derived: `AnimClass::GetCoords @ 0x00422BE0` — with an owner at
/// `Anim+0xCC` it returns `stored + owner->GetCoords()`, otherwise the
/// stored coordinate unchanged. This is the only correct way to read an
/// anim's world position: [`AnimObject::world_coord`] is owner-relative
/// whenever `owner_entity` is set, exactly as native stores it.
///
/// Returns `None` only when the anim does not exist.
///
/// VERA-internal, gamemd equivalent UNREACHABLE: an anim naming an owner
/// the store no longer holds is treated as unattached, so the stored
/// coordinate is returned as-is. Native cannot produce that state —
/// `AnimClass::Detach @ 0x00425150` runs from the owner's own uninit, via
/// `ObjectClass::Detach_From_All_Lists`, before the pointer can dangle, and
/// this engine mirrors it in `anim_pointer_expired`. The fallback
/// exists so every caller agrees on one behaviour instead of one panicking
/// and another silently dropping the anim; treating a dangling owner as no
/// owner is also the only reading under which the stored coordinate means
/// anything.
pub fn anim_absolute_coord(
    entities: &EntityStore,
    anims: &AnimStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
) -> Option<AnimWorldCoord> {
    Some(anim_world_coords(anims.get(id)?, entities, terrain))
}

/// Intern now every name a presentation anim of type `config` may intern
/// on a later visit: the types it can become or make (`Next=`,
/// `TrailerAnim=`, `ExpireAnim=`, `BounceAnim=`) and their StopSounds.
/// A game loaded or rejoined while the anim lives lacks the anim, so the
/// interner must not wait for its visits to learn them.
pub(super) fn intern_presentation_chain<'r>(
    interner: &mut StringInterner,
    rules: &'r RuleSet,
    config: &'r AnimTypeRuntimeConfig,
) {
    // The names are borrowed from the rules, which the interning leaves
    // alone.
    let children = |config: &'r AnimTypeRuntimeConfig| {
        [
            config.next.as_deref(),
            config.trailer_anim.as_deref(),
            config.expire_anim.as_deref(),
            config.bounce_anim.as_deref(),
        ]
        .into_iter()
        .flatten()
    };
    // Most effect anims name none of these, and for them neither list
    // allocates; only a type with a chain pays for walking it.
    let mut pending: Vec<&str> = children(config).collect();
    let mut seen: Vec<&str> = Vec::new();
    while let Some(name) = pending.pop() {
        if seen.contains(&name) {
            continue;
        }
        interner.intern(name);
        if let Some(child) = rules.art().anim_runtime_config(name) {
            if let Some(sound) = child.stop_sound.as_deref() {
                interner.intern(sound);
            }
            pending.extend(children(child));
        }
        seen.push(name);
    }
}

/// Whether a presentation anim lost its owner or the owner no longer exists.
pub(crate) fn presentation_anim_orphaned(
    entities: &EntityStore,
    anims: &AnimStore,
    id: AnimId,
) -> bool {
    anims.get(id).is_some_and(|anim| {
        anim.is_presentation()
            && (anim.runtime.inactive
                || anim
                    .owner_entity
                    .is_some_and(|owner| !entities.is_object_alive(owner)))
    })
}

impl Simulation {
    /// The presentation anims ([`AnimConstructorInput::Presentation`]) that
    /// draw this frame, each with its layer, in the order they were made. The
    /// picture draws each where Display would hold it as an ordinary anim
    /// (`Simulation::picture_draw_order`).
    pub fn presentation_anims(
        &self,
    ) -> impl Iterator<Item = (AnimId, crate::sim::world::display_layers::DisplayLayer)> + '_ {
        presentation_anims(&self.substrate.anims)
    }
}

/// The presentation anims ([`AnimConstructorInput::Presentation`]) that
/// draw this frame, each with its layer, in the order they were made. The
/// picture draws each where Display would hold it as an ordinary anim
/// (`Simulation::picture_draw_order`).
pub fn presentation_anims(
    anims: &AnimStore,
) -> impl Iterator<Item = (AnimId, crate::sim::world::display_layers::DisplayLayer)> + '_ {
    anims
        .presentation_iter()
        .filter(|(id, _)| !anims.local_delete_queued(**id))
        .filter_map(|(&id, anim)| Some((id, anim.presentation_layer()?)))
}

impl Simulation {
    /// Every Anim's [`Self::anim_absolute_coord`], in one walk of the store,
    /// the local anims last: the presentation places what it draws by these.
    pub fn anim_absolute_coords(&self) -> impl Iterator<Item = (AnimId, AnimWorldCoord)> + '_ {
        anim_absolute_coords(
            &self.substrate.entities,
            &self.substrate.anims,
            self.map.resolved_terrain.as_ref(),
        )
    }
}

/// Every Anim's [`Self::anim_absolute_coord`], in one walk of the store,
/// the local anims last: the presentation places what it draws by these.
pub fn anim_absolute_coords<'w>(
    entities: &'w EntityStore,
    anim_store: &'w AnimStore,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
) -> impl Iterator<Item = (AnimId, AnimWorldCoord)> + 'w {
    let terrain = resolved_terrain;
    let anims = anim_store;
    anims
        .iter()
        .chain(anims.local_iter())
        .map(move |(&id, anim)| (id, anim_world_coords(anim, entities, terrain)))
}

pub(crate) fn anim_owner_coords(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    owner_id: u64,
) -> Option<AnimWorldCoord> {
    // A terrain owner's centre is its GetCoords (Terrain VT+48 ->
    // Object5F65A0), for the Ares terrain fire.
    if !entities.contains(owner_id) {
        let centre = terrain_objects.get(owner_id)?.world_coord();
        return Some(AnimWorldCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z,
        });
    }
    let (owner, owner_status) = entities.get_with_status(owner_id)?;
    Some(anim_owner_world_coords(
        owner,
        owner_status.on_bridge(),
        terrain,
    ))
}

/// Anim Destroy's owner callback (Techno710410 -> Object5F6DA0) clears
/// other owner references, not Building damage-fire slots. Those clear
/// only when this Anim broadcasts its own pointer expiry (44EA45).
pub(crate) fn detach_anim_from_owner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) -> Option<u64> {
    // A terrain owner's +60 is the Object base, which keeps no anim.
    if let Some(terrain) = substrate.anims.owner_terrain(id) {
        set_anim_owner_object(
            substrate,
            interner,
            terrain_objects,
            resolved_terrain,
            id,
            None,
            rules,
        );
        return Some(terrain);
    }
    let owner = substrate.anims.get(id)?.owner_entity?;
    if let Some((entity, rare_links)) = substrate.entities.get_mut_with_rare_links(owner) {
        entity.attached_anim_expired(id, rare_links);
    }
    set_anim_owner_object(
        substrate,
        interner,
        terrain_objects,
        resolved_terrain,
        id,
        None,
        rules,
    );
    Some(owner)
}

impl Simulation {
    /// [`anim_pointer_expired`] on the world's owners, for callers that hold the world.
    pub(crate) fn anim_pointer_expired(
        &mut self,
        id: AnimId,
        expired_id: u64,
        rules: &RuleSet,
    ) -> bool {
        anim_pointer_expired(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            expired_id,
            rules,
        )
    }
}

/// Anim PointerExpired425150 removes Display, calls owner+60, clears +CC,
/// sets +19B and Mark(REMOVE). Stored relative coordinates remain unchanged.
/// Normal SetOwner(NULL) would instead convert and potentially resubmit.
/// Its independent attached-Bullet arm clears +17C before UnInit (4251AD).
/// Native comparisons: tools/spatial_oracle/display_anim_owner.json.
///
/// AI checks +19B at42435F after its bounce/trailer/DropZone prefix. The
/// same gate serves owner expiry, occupied-cell424358 and the later
/// IsAnimatedTiberium424427 writer; the latter finishes its current visit.
pub(crate) fn anim_pointer_expired(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    expired_id: u64,
    rules: &RuleSet,
) -> bool {
    let mut changed = false;
    let owner = substrate
        .anims
        .get(id)
        .and_then(|anim| anim.owner_entity.or(anim.owner_terrain));
    if owner == Some(expired_id)
        && !substrate
            .anims
            .get(id)
            .is_some_and(|anim| anim.cloak_detach_exempt)
    {
        substrate.display.remove(id);
        if let Some((entity, rare_links)) = substrate.entities.get_mut_with_rare_links(expired_id) {
            entity.attached_anim_expired(id, rare_links);
        }
        substrate.release_anim_owner_reference(id);
        substrate.mark_anim_display(id, false);
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.runtime.inactive = true;
        }
        changed = true;
    }
    // Phobos `AnimClass+0x108` AttachedSystem pointer expiry (`0x0062E08B`):
    // the particle system's teardown clears the anim's cached pointer; the
    // anim itself stays alive.
    if substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.attached_system == Some(expired_id))
    {
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.attached_system = None;
        }
        changed = true;
    }
    // Independent later +17C arm4251AD..4251C8. Clear before UnInit;
    // the owner arm above does not suppress this callback.
    if substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.attached_bullet == Some(expired_id))
    {
        substrate.anims.set_attached_bullet(id, None);
        destroy_anim_with_context(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
        changed = true;
    }
    changed
}

impl Simulation {
    /// Manual frame writer62979A..6297D7: restart the owned stage timer,
    /// write its reload rate (+C0 at6297B7), then set the requested frame.
    /// The animation remains in Logic and must retain this rate on expiry.
    pub(crate) fn set_anim_manual_frame(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: AnimId,
        frame: i32,
        duration: u16,
    ) {
        let current = session.binary_frame() as i32;
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.runtime.frame_timer = CdTimer::started(current, i32::from(duration));
            anim.runtime.rate_reload = duration;
            anim.runtime.current_frame = frame;
        }
    }
}

impl Simulation {
    /// Reconcile saved Phobos anim state with the rules the game loads under.
    ///
    /// Phobos does not save `AttachedAnimPosition` per animation; its
    /// `AttachTo` and `_GetCenterCoords` hooks read the current type's
    /// `AttachedAnimPosition` (`Ext/Anim/Hooks.cpp:377-414`), and
    /// `AnimExt::Serialize` saves only the cached `FirepowerMult`
    /// (`Ext/Anim/Body.cpp:438-461`, default 1.0). VERA caches both per anim,
    /// so after load its attachment mode is rederived from the current type
    /// (unattached anims and every anim with Phobos off take `default`) and
    /// the multiplier is kept only while Phobos plays (otherwise 1.0).
    /// A saved invoker whose Techno is no longer in the entity table is
    /// cleared like `AnimExt::InvalidateTechnoPointers`, while its cached
    /// `InvokerHouse` stays.
    pub(crate) fn restore_phobos_anim_state_after_load(&mut self, rules: &RuleSet) {
        let phobos = rules.phobos();
        let ids: Vec<AnimId> = self.substrate.anims.iter().map(|(&id, _)| id).collect();
        for id in ids {
            let Some(anim) = self.substrate.anims.get(id) else {
                continue;
            };
            let type_id = anim.type_id;
            let attached = anim.owner_entity.is_some() || anim.owner_terrain.is_some();
            let position = if phobos && attached {
                self.interner.anim_type_config(type_id, rules).map_or(
                    crate::rules::art_data::AttachedAnimPosition::Default,
                    |config| config.phobos_attached_anim_position,
                )
            } else {
                crate::rules::art_data::AttachedAnimPosition::Default
            };
            let multiply = if phobos {
                anim.phobos_firepower_mult
            } else {
                NativeF64Bits::ONE
            };
            let clear_invoker = anim
                .invoker
                .is_some_and(|id| self.substrate.entities.get(id).is_none());
            let invoker_house = anim.invoker_house;
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.phobos_attached_position = position;
                anim.phobos_firepower_mult = multiply;
            }
            if clear_invoker {
                self.substrate.anims.set_invoker(id, None, invoker_house);
            }
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// Mutation of the retained Anim+198 byte belongs to its instance owner.
    pub(crate) fn set_anim_no_effects(&mut self, id: AnimId, no_effects: bool) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.no_effects = no_effects;
        }
    }
    pub(crate) fn clear_damage_fire_anim_reference(&mut self, id: AnimId) {
        let link = self
            .anims
            .get_mut(id)
            .and_then(|anim| anim.take_damage_fire_slot());
        if let Some((owner, slot)) = link
            && let Some(fires) = self.entities.damage_fires_stored_mut(owner)
            && fires.anim_ids()[usize::from(slot)] == Some(id)
        {
            fires.clear_slot(usize::from(slot));
        }
    }
    pub(crate) fn mark_anim_display(&mut self, id: AnimId, marked: bool) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.display.marked_on_map = marked;
        }
    }
    /// Retail gamemd.exe SetOwnerObject424B79..424BB6 and active-scenario
    /// destructor42291A..42295B clear Object+84 only for the last attached
    /// Anim. Scan the whole retained array, excluding only this Anim: inactive,
    /// concealed and pending-delete entries still count while CC names owner.
    /// Owner+17C is bare RET5F43C0 for supported Techno owners. Rust world
    /// disposal drops the stores; it does not simulate native gate0 exit teardown.
    pub(crate) fn release_last_anim_owner_flag(&mut self, id: AnimId) {
        // A presentation anim never raised the flag, and the scan below does
        // not count it.
        let Some(owner) = self
            .anims
            .get(id)
            .filter(|anim| !anim.is_presentation())
            .and_then(|anim| anim.owner_entity)
        else {
            return;
        };
        if !self.anims.another_owned_by(id, owner)
            && let Some(entity) = self.entities.get_mut(owner)
        {
            entity.set_attached_anim_flag(false);
        }
    }

    /// Clear only CC, without SetOwner's coordinate conversion or display
    /// submission (422961 / 425190). Callers own the distinct +60 and +84
    /// effects: PointerExpired clears CC without releasing the retained flag.
    pub(crate) fn release_anim_owner_reference(&mut self, id: AnimId) -> Option<u64> {
        // Runs in every game: only the Ares terrain fire gives an anim a
        // terrain owner, and without one this falls through to the stock clear.
        if let Some(Some(terrain)) = self.anims.set_owner_terrain(id, None) {
            return Some(terrain);
        }
        self.anims.set_owner_entity(id, None)?
    }
    pub(crate) fn set_anim_frame_and_z_adjust(&mut self, id: AnimId, frame: i32, z_adjust: i32) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.runtime.current_frame = frame;
            anim.z_adjust = z_adjust;
        }
    }
    /// Apply CellClass's producer-owned `AnimClass +0x100` write after the
    /// delay-zero constructor has already run `Middle`.
    pub(crate) fn set_terrain_anim_z_adjust_after_construction(
        &mut self,
        id: AnimId,
        z_adjust: i32,
    ) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        if !anim.terrain_attached || anim.z_adjust != 0 {
            return false;
        }
        anim.z_adjust = z_adjust;
        true
    }
    /// A producer's plain post-construction `AnimClass +0x100` (ZAdjust)
    /// write, such as CaptureUnit's building ring (`0x00471F66`).
    pub(crate) fn set_anim_z_adjust(&mut self, id: AnimId, z_adjust: i32) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.z_adjust = z_adjust;
        true
    }
    /// A producer's plain Anim+19D store. Mirage's attached-ring tail
    /// `746A9C..746B19` changes drawing without suspending the Anim AI.
    pub(crate) fn set_anim_hidden(&mut self, id: AnimId, hidden: bool) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.draw_runtime.hidden = hidden;
        anim.viewer_hidden = None;
        true
    }

    /// Anim+19D per viewer: `viewers` holds named houses' bytes and
    /// `other_hidden` every other viewer's. Ares common Launch100330DC writes
    /// it once, from the alliance relation at construction rather than a live
    /// visibility query; the disguised ring tail writes it every frame.
    pub(crate) fn set_anim_viewer_hidden(
        &mut self,
        id: AnimId,
        viewers: Vec<(InternedId, bool)>,
        other_hidden: bool,
    ) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.viewer_hidden = Some(AnimViewerHidden {
                viewers,
                other_hidden,
            });
        }
    }
    /// `AnimClass::SetOwnerHouse @ 0x00424CA0`: store `+0x180`.
    pub(crate) fn set_anim_owner_house(&mut self, id: AnimId, house: InternedId) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.owner_house = Some(house);
        true
    }
    /// `Phobos AnimExt::SetInvoker` (`Ext/Anim/Body.cpp:28-45`): store the
    /// invoker Techno and its House together.
    pub(crate) fn set_anim_invoker(
        &mut self,
        id: AnimId,
        invoker: Option<u64>,
        house: Option<InternedId>,
    ) -> bool {
        self.anims.set_invoker(id, invoker, house)
    }

    /// Phobos `AnimExt::IsTechnoTrailerAnim` (`Ext/Aircraft/Hooks.cpp`,
    /// `0x00414F10`): visibility falls back to the invoker when an aircraft
    /// trailer has no owner object.
    pub(crate) fn mark_anim_techno_trailer(&mut self, id: AnimId) -> bool {
        self.anims.mark_techno_trailer_anim(id)
    }

    /// `Phobos AnimTypeExt::ProcessDestroyAnims`' death-unit facts
    /// (`Ext/AnimType/Body.cpp:55-70`): `FromDeathUnit` and the inherited
    /// facing/turret facts a `CreateUnit` anim consumes.
    pub(crate) fn set_anim_death_facts(
        &mut self,
        id: AnimId,
        from_death_unit: bool,
        facing: Option<u8>,
        has_turret: bool,
        turret_facing: Option<u16>,
    ) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.from_death_unit = from_death_unit;
        anim.death_unit_facing = facing;
        anim.death_unit_has_turret = has_turret;
        anim.death_unit_turret_facing = turret_facing;
        true
    }

    /// `0x00424C90`: store `+0x17C`, the bullet whose expiry ends the anim.
    pub(crate) fn set_anim_attached_bullet(&mut self, id: AnimId, bullet: Option<u64>) -> bool {
        self.anims.set_attached_bullet(id, bullet)
    }

    /// Kratos `SetAnimCreater`: store the anim's creator Techno id.
    pub(crate) fn set_anim_kratos_creator(&mut self, id: AnimId, creator: Option<u64>) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.kratos_creator = creator;
        true
    }
}
