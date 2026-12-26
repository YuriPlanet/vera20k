//! Phobos `DelayedFire.*` firing delay, firing-sequence pause, and animation
//! subsystem (`Ext/Techno/Body.cpp:699-749`, `CreateDelayedFireAnim`,
//! `ResetDelayedFireTimer`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::{
    AnimConstructorInput, AnimWorldCoord, destroy_anim, spawn_anim_at_world_with_constructor,
};
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::fire_coord::{FireSource, delayed_fire_anim_coordinate};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{
    AlphaShapes, ExpiryListeners, FrameChannel, ObjectSubstrate, SimSoundEvent,
};
use vera20k_sim_world::sim::game_entity_state::PhobosDelayedFireState;

/// Outcome of [`handle_delayed_fire_with_pause_sequence`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DelayedFireDecision {
    /// Proceed with firing the weapon this frame.
    Proceed,
    /// Hold the shot while `DelayedFireTimer` counts down.
    Delay,
}

/// Whether `entity`'s active `DelayedFire` state pauses its firing sequence /
/// counter (`DelayedFire.PauseFiringSequence=yes`).
#[inline]
pub(crate) fn is_firing_sequence_paused(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity
        .seldom
        .phobos_delayed_fire
        .as_deref()
        .is_some_and(|state| state.sequence_paused)
}

/// Phobos `TechnoExt::ResetDelayedFireTimer` (`Ext/Techno/Body.cpp:658-660`):
/// clears the delayed-fire timer, active weapon index, and pause latch, and
/// removes the spawned delayed-fire animation when either the weapon's
/// `DelayedFire.RemoveAnimOnNoDelay` or the anim type's
/// `DelayedFireRemoveOnNoDelay` is enabled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reset_delayed_fire_timer(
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
    firer_id: u64,
    weapon_override: Option<&WeaponType>,
    rules: &RuleSet,
) {
    let weapon_remove = weapon_override
        .and_then(|weapon| weapon.delayed_fire(rules.phobos()))
        .is_some_and(|cfg| cfg.remove_anim_on_no_delay)
        || (weapon_override.is_none()
            && substrate.entities.get(firer_id).is_some_and(|entity| {
                let Some(state) = entity.seldom.phobos_delayed_fire.as_deref() else {
                    return false;
                };
                state.weapon_index >= 0
                    && interner
                        .object_type_in_category(entity.type_ref(), entity.category().into(), rules)
                        .and_then(|obj| {
                            combat_weapon::get_weapon_record(
                                entity,
                                obj,
                                state.weapon_index,
                                &substrate.entities,
                                rules,
                                interner,
                            )
                        })
                        .and_then(|record| record.weapon_id.and_then(|id| rules.weapon(id)))
                        .and_then(|weapon| weapon.delayed_fire(rules.phobos()))
                        .is_some_and(|cfg| cfg.remove_anim_on_no_delay)
            }));
    let Some(state) = substrate
        .entities
        .get_mut(firer_id)
        .and_then(|entity| entity.seldom.phobos_delayed_fire.take())
    else {
        return;
    };
    let remove_by_weapon = weapon_remove;

    let Some(anim_id) = state.current_anim else {
        return;
    };
    let remove_by_anim_type = substrate
        .anims
        .get(anim_id)
        .and_then(|anim| rules.art().anim_runtime_config(interner.resolve(anim.type_id())))
        .is_some_and(|cfg| cfg.phobos_delayed_fire_remove_on_no_delay);

    if remove_by_weapon || remove_by_anim_type {
        destroy_anim(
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
            anim_id,
            rules,
        );
    }
}

/// Phobos `TechnoExt::HandleDelayedFireWithPauseSequence`
/// (`Ext/Techno/Body.cpp:699-749`), called for `Unit` and `Infantry` firing
/// visits right before firing admission finishes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_delayed_fire_with_pause_sequence(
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
    houses: &Houses,
    fire_source: &FireSource,
    obj: &ObjectType,
    weapon_index: i32,
    weapon: &WeaponType,
    rules: &RuleSet,
) -> DelayedFireDecision {
    if !matches!(
        fire_source.category,
        EntityCategory::Unit | EntityCategory::Infantry
    ) {
        return DelayedFireDecision::Proceed;
    }
    let firer_id = fire_source.stable_id;
    let frame = session.binary_frame() as i32;
    let (open_transport_id, burst_index, prev_weapon_index, has_started, expired, has_state) = {
        let Some(entity) = substrate.entities.get(firer_id) else {
            return DelayedFireDecision::Proceed;
        };
        let open_transport_id = entity.passenger_role().open_transport_id();
        let burst_index = entity.seldom.weapon_burst.index();
        let (prev_weapon_index, has_started, expired, has_state) =
            match entity.seldom.phobos_delayed_fire.as_deref() {
                Some(state) => (
                    state.weapon_index,
                    state.has_started(),
                    state.timer.expired(frame),
                    true,
                ),
                None => (-1, false, false, false),
            };
        (
            open_transport_id,
            burst_index,
            prev_weapon_index,
            has_started,
            expired,
            has_state,
        )
    };
    let in_open_transport = open_transport_id.is_some();

    let Some(config) = weapon.delayed_fire(rules.phobos()) else {
        if has_state {
            reset_delayed_fire_timer(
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
                firer_id,
                None,
                rules,
            );
        }
        return DelayedFireDecision::Proceed;
    };
    let Some(duration) = config.duration else {
        if has_state {
            reset_delayed_fire_timer(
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
                firer_id,
                None,
                rules,
            );
        }
        return DelayedFireDecision::Proceed;
    };

    if (config.skip_in_transport && in_open_transport)
        || (config.only_on_initial_burst && burst_index != 0)
    {
        if has_state {
            reset_delayed_fire_timer(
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
                firer_id,
                None,
                rules,
            );
        }
        return DelayedFireDecision::Proceed;
    }

    // Weapon switched mid-delay: reset the previous delayed-fire countdown and
    // clean up its animation if configured.
    if prev_weapon_index != -1 && prev_weapon_index != weapon_index {
        reset_delayed_fire_timer(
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
            firer_id,
            None,
            rules,
        );
    } else if has_started {
        if !expired {
            if config.pause_firing_sequence
                && let Some(entity) = substrate.entities.get_mut(firer_id)
                && let Some(state) = entity.seldom.phobos_delayed_fire.as_deref_mut()
            {
                state.sequence_paused = true;
            }
            return DelayedFireDecision::Delay;
        }
        // Countdown completed: clear state and let the shot fire this frame.
        if let Some(entity) = substrate.entities.get_mut(firer_id) {
            entity.seldom.phobos_delayed_fire = None;
        }
        return DelayedFireDecision::Proceed;
    }

    // Start a fresh countdown using `GeneralUtils::GetRangedRandomOrSingleValue`.
    let delay = if duration.is_single() {
        duration.low
    } else {
        rng.next_range_i32_inclusive(duration.low, duration.high)
    };
    if delay <= 0 {
        reset_delayed_fire_timer(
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
            firer_id,
            Some(weapon),
            rules,
        );
        return DelayedFireDecision::Proceed;
    }

    // Spawn the delayed-fire animation if configured.
    let anim_name = if in_open_transport {
        config
            .open_topped_animation
            .as_deref()
            .or(config.animation.as_deref())
    } else {
        config.animation.as_deref()
    };
    let current_anim = anim_name.and_then(|name| {
        let coord = delayed_fire_anim_coordinate(
            &substrate.entities,
            interner,
            terrain_objects,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            rules,
            fire_source,
            obj,
            weapon_index,
            burst_index,
            config.center_anim_on_firer,
            config.anim_offset,
            config.anim_on_turret,
        );
        let coordinate = AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let (rx, ry, sub_x, sub_y, level) = coordinate.to_cell_sub_z();
        let attach_owner = open_transport_id.unwrap_or(firer_id);
        let descriptor = AnimClassSpawnDescriptor {
            loop_count: 1,
            draw_flags: 0x600,
            owner: config.anim_is_attached.then_some(attach_owner),
            ..AnimClassSpawnDescriptor::new(interner.intern(name), rx, ry, sub_x, sub_y, level)
        };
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
            coordinate,
            AnimConstructorInput::Runtime,
            Some(houses),
        )
        .ok()
    });

    if let Some(entity) = substrate.entities.get_mut(firer_id) {
        entity.seldom.phobos_delayed_fire = Some(Box::new(PhobosDelayedFireState {
            timer: CdTimer::started(frame, delay),
            weapon_index,
            sequence_paused: config.pause_firing_sequence,
            current_anim,
        }));
    }

    DelayedFireDecision::Delay
}
