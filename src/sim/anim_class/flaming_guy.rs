//! Anim425670, destination425D10 and admission4260F0. This is independent
//! of BounceClass: the runner uses ObjectClass's retained free-fall state.

use super::{AnimId, AnimWorldCoord};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::{
    art_data::AnimTypeRuntimeConfig, overlay_types::OverlayTypeRegistry, ruleset::RuleSet,
};
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::spawn::spawn_named_anim;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{
    ground_pose::{corrected_deck_z, deck_surface_z, query_ground_height, z_at_height},
    locomotor::MovementLayer,
};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::object_fall::ObjectFallState;
use crate::sim::occupancy::RawCellKey;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectKind;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::update_alpha_shape;
use crate::util::direction::direction_delta;
use crate::util::direction_tables::{dir_from_facing16, facing16_between};
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct FlamingGuyState {
    destination: Option<AnimWorldCoord>,
    retries: i32,
    expired: bool,
    fall: ObjectFallState,
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "flaming_guy_tests.rs"]
mod tests;

fn point(coord: AnimWorldCoord) -> DriveCoord {
    DriveCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}

fn center((x, y): (i16, i16)) -> AnimWorldCoord {
    AnimWorldCoord {
        x: i32::from(x) * 256 + 128,
        y: i32::from(y) * 256 + 128,
        z: 0,
    }
}

fn neighbor(cell: (i16, i16), direction: u8) -> (i16, i16) {
    let (dx, dy) = direction_delta(direction).expect("native eight-way direction");
    (
        cell.0.wrapping_add(dx as i16),
        cell.1.wrapping_add(dy as i16),
    )
}

fn expire(state: &mut FlamingGuyState, runtime: &mut super::AnimRuntime, running: i32, now: i32) {
    state.expired = true;
    runtime.rate_reload = 1;
    runtime.frame_timer.start(now, 1);
    runtime.current_frame = running.wrapping_mul(8).wrapping_add(1);
}

/// Anim425670 / 4260F0 split the stock ground and deck at the midpoint,
/// with ties on the ground. Keep that layer choice relative to the two actual
/// surfaces for a live fixed deck, including a deck lower than the floor.
fn runner_prefers_deck(z: i32, ground: i32, fixed_deck: Option<i32>) -> bool {
    if let Some(deck) = fixed_deck {
        z.abs_diff(deck) < z.abs_diff(ground)
    } else {
        z.wrapping_sub(ground) > 2 * GROUND_LEVEL_HEIGHT_LEPTONS
    }
}

/// Native4260F0 reads raw occupation, not mover pathfinding costs.
fn flaming_guy_can_enter(
    raw_occupation: &RawCellOccupationGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    coord: AnimWorldCoord,
    candidate: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(candidate);
    let level_z =
        i32::from(cells.ground_fields(cell).0 as i8).wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
    let key = RawCellKey::from_native(terrain, cell);
    if cells.flags(cell) & 0x100 != 0
        && runner_prefers_deck(coord.z, level_z, corrected_deck_z(terrain, cell))
    {
        return raw_occupation.bits_at(key, MovementLayer::Bridge) & 0xE0 == 0;
    }
    if matches!(cells.land_type(cell), 3 | 10 | 4) {
        return false;
    }
    let overlay = cell_overlay(resolved_terrain, overlays, cell).overlay_id;
    if overlay
        .and_then(|id| registry.and_then(|registry| registry.flags(id)))
        .is_some_and(|flags| flags.wall)
    {
        return false;
    }
    raw_occupation.bits_at(key, MovementLayer::Ground) & 0xE0 == 0
        && level_z.wrapping_sub(coord.z) <= 2 * GROUND_LEVEL_HEIGHT_LEPTONS
}

///425D10: X-outer/Y-inner [-5,+5), biased strict nearest, then diagonal,
///X, Y. Only a failed water route spends the one Scenario fallback draw.
fn flaming_guy_next_coord(
    playfield_bounds: Option<PlayfieldBounds>,
    raw_occupation: &RawCellOccupationGrid,
    rng: &mut SimRng,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    coord: AnimWorldCoord,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<AnimWorldCoord> {
    let current = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    let mut best = None;
    let mut distance = 10000;
    if let Some(terrain) = resolved_terrain {
        let cells = NativeCellQuery::canonical(terrain);
        for dx in -5i32..5 {
            for dy in -5i32..5 {
                let candidate = (
                    current.0.wrapping_add(dx as i16),
                    current.1.wrapping_add(dy as i16),
                );
                if !crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                    (i32::from(candidate.0), i32::from(candidate.1)),
                    playfield_bounds,
                    Some(terrain),
                    Some(&cells),
                ) {
                    continue;
                }
                let cell = cells.lookup(candidate);
                if cells.land_type(cell) != 2 || cells.flags(cell) & 0x100 != 0 {
                    continue;
                }
                let selected = cells.coord(cell);
                if cells.flags(cells.lookup(neighbor(selected, 6))) & 0x100 != 0
                    || cells.flags(cells.lookup(neighbor(selected, 0))) & 0x100 != 0
                {
                    continue;
                }
                let raw = if cells.coord(cell) == current {
                    0
                } else {
                    crate::util::native_x87::sqrt_approx_length([dx, dy, 0])
                };
                let score = raw - if dx > 0 || dy > 0 { 3 } else { 0 };
                if score < distance {
                    best = Some(candidate);
                    distance = score;
                }
            }
        }
    }
    if let Some(target) = best {
        let x = current
            .0
            .wrapping_add((i32::from(target.0) - i32::from(current.0)).signum() as i16);
        let y = current
            .1
            .wrapping_add((i32::from(target.1) - i32::from(current.1)).signum() as i16);
        for cell in [(x, y), (x, current.1), (current.0, y)] {
            if flaming_guy_can_enter(
                raw_occupation,
                resolved_terrain,
                overlays,
                coord,
                cell,
                registry,
            ) {
                return Some(center(cell));
            }
        }
    }
    let start = rng.next_range_i32_inclusive(0, 7) as u8;
    for offset in 0..8 {
        let candidate = neighbor(current, start.wrapping_add(offset) & 7);
        if flaming_guy_can_enter(
            raw_occupation,
            resolved_terrain,
            overlays,
            coord,
            candidate,
            registry,
        ) {
            return Some(center(candidate));
        }
    }
    None
}

/// Original425670 then ObjectAI5F3E70, before the ordinary Anim AI tail.
pub(super) fn anim_flaming_guy_ai(
    playfield_bounds: Option<PlayfieldBounds>,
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
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let now = session.binary_frame() as i32;
    let Some(anim) = substrate.anims.get_mut(id) else {
        return;
    };
    let mut state = anim.flaming_guy.take().unwrap_or_default();
    let mut coord = anim.world_coord;
    if !state.expired {
        anim.runtime.rate_reload = 0;
        anim.runtime.frame_timer.start(now, 0);
    }
    let mut begin_expiry = false;
    if state.destination.is_none() || state.expired {
        if !state.fall.falling() && !state.expired {
            state.destination = flaming_guy_next_coord(
                playfield_bounds,
                &substrate.raw_cell_occupation,
                &mut *rng,
                resolved_terrain.as_ref(),
                overlay_grid.as_ref(),
                coord,
                registry,
            );
            begin_expiry = state.destination.is_none();
        }
    } else {
        let destination = state.destination.expect("running destination");
        let distance = crate::util::native_x87::distance_3d_leptons(
            [coord.x, coord.y, 0],
            [destination.x, destination.y, 0],
        );
        let mut moved = false;
        if distance < 19 {
            if !state.fall.falling() {
                // Selection/RNG precedes the water/retry termination tests.
                let next = flaming_guy_next_coord(
                    playfield_bounds,
                    &substrate.raw_cell_occupation,
                    &mut *rng,
                    resolved_terrain.as_ref(),
                    overlay_grid.as_ref(),
                    coord,
                    registry,
                );
                let water = resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cells = NativeCellQuery::canonical(terrain);
                    let cell = cells.lookup_world(destination.x, destination.y);
                    matches!(cells.land_type(cell), 2 | 6)
                        && crate::sim::movement::air_movement::object_height_in_query(
                            point(coord),
                            false,
                            Some(&cells),
                        ) <= GROUND_LEVEL_HEIGHT_LEPTONS
                });
                if next.is_none() || state.retries > 6 || water {
                    begin_expiry = true;
                } else {
                    state.retries = state.retries.wrapping_add(1);
                    coord.x = destination.x;
                    coord.y = destination.y;
                    state.destination = next;
                    moved = true;
                }
            }
        } else {
            let facing = facing16_between([coord.x, coord.y], [destination.x, destination.y]);
            [coord.x, coord.y] =
                crate::util::native_trig::facing_step_world_xy([coord.x, coord.y], facing, 18);
            moved = true;
        }
        if moved && let Some(terrain) = resolved_terrain.as_ref() {
            let cells = NativeCellQuery::canonical(terrain);
            let old_z = coord.z;
            let ground =
                query_ground_height(&cells, point(coord)).expect("native runner ground slope");
            let cell = cells.lookup_world(coord.x, coord.y);
            let fixed_deck = corrected_deck_z(terrain, cell);
            let on_deck = if fixed_deck.is_some() {
                runner_prefers_deck(old_z, ground, fixed_deck)
            } else {
                old_z > ground.wrapping_add(2 * GROUND_LEVEL_HEIGHT_LEPTONS)
            };
            coord.z = if on_deck {
                fixed_deck.unwrap_or_else(|| z_at_height(ground, 0, true))
            } else {
                ground
            };
            if !state.fall.falling() {
                let ground =
                    query_ground_height(&cells, point(coord)).expect("native runner ground slope");
                if coord.z >= deck_surface_z(&cells, cell, ground) {
                    let position = cells.coord(cell);
                    if cells.flags(cell) & 0x100 == 0
                        && cells.flags(cells.lookup(neighbor(position, 6))) & 0x100 == 0
                        && cells.flags(cells.lookup(neighbor(position, 0))) & 0x100 == 0
                    {
                        state.fall.begin_fall();
                    }
                }
            }
        }
    }
    let mut retire = false;
    if let Some(anim) = substrate.anims.get_mut(id) {
        if begin_expiry {
            state.destination = None;
            expire(&mut state, &mut anim.runtime, config.running_frames, now);
        } else if !state.expired && config.running_frames != 0 {
            let offset = state.destination.map_or(0, |destination| {
                let facing = facing16_between([coord.x, coord.y], [destination.x, destination.y]);
                i32::from(dir_from_facing16(facing).wrapping_neg().wrapping_sub(1) & 7)
                    .wrapping_mul(config.running_frames)
            });
            anim.runtime.current_frame = (now / 3) % config.running_frames + offset;
        } else if state.expired {
            // GetImage returns raw frames, including Shadow's second half.
            retire = anim.runtime.current_frame
                >= config
                    .raw_shp_frame_count
                    .unwrap_or(anim.effective_end)
                    .wrapping_div(2)
                    .wrapping_sub(1);
        }
        anim.world_coord = coord;
    }
    if retire {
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
            id,
            rules,
        );
    }

    // `ObjectClass::AI` (`0x00423B1E`) opens with Ares'
    // `ObjectClass_Update_AlphaLight` (hook `0x005F3E70`,
    // `Ares.dll 10047730`): the glow moves to the runner's spot before the
    // fall below, and before any splash it spawns.
    if rules.ares() {
        update_alpha_shape(
            &substrate.entities,
            &substrate.anims,
            &substrate.voxel_anims,
            &substrate.particle_systems,
            &*interner,
            &*terrain_objects,
            &*projectiles,
            resolved_terrain.as_ref(),
            power_states,
            &mut *alpha_shapes,
            session.binary_frame(),
            id,
            ObjectKind::Anim,
            rules,
        );
    }

    // ObjectAI5F3F11..5F413A. Anim's PerCell callback is the base no-op;
    // no parachute/bomb producers select this stock runner.
    if state.fall.falling() {
        coord.z = coord.z.wrapping_add(state.fall.rate());
        let ground = resolved_terrain
            .as_ref()
            .map(|terrain| {
                query_ground_height(&NativeCellQuery::canonical(terrain), point(coord))
                    .expect("native falling runner ground slope")
            })
            .unwrap_or(0);
        let landed = coord.z <= ground;
        if landed {
            coord.z = ground;
            state.fall.finish();
        }
        state.fall.advance_rate(
            rules.general.parachute_max_fall_rate,
            rules.general.no_parachute_max_fall_rate,
            rules.ares_form(),
        );
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.world_coord = coord;
            if landed {
                expire(&mut state, &mut anim.runtime, config.running_frames, now);
            }
        }
        if landed
            && resolved_terrain.as_ref().is_some_and(|terrain| {
                let cells = NativeCellQuery::canonical(terrain);
                cells.land_type(cells.lookup_world(coord.x, coord.y)) == 2
            })
            && let Some(name) = rules.combat_damage.splash_list.first()
        {
            spawn_named_anim(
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
                waves,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                name,
                AnimWorldCoord {
                    z: coord.z.wrapping_add(3),
                    ..coord
                },
                0,
                0x600,
                0,
            );
        }
    }
    if let Some(anim) = substrate.anims.get_mut(id) {
        anim.flaming_guy = Some(state);
    }
}
