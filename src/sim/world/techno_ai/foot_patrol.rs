//! Unit740B10 -> Foot Mission_Patrol4D4280, also inherited by Infantry.
//! The post is a retained CellClass pointer, independent of ArchiveTarget.
//! The existing scan, range, Approach, concrete setters and idle receivers own
//! their side effects; MissionClass owns the returned delay's timer write.

use super::{ObjectAiCtx, Simulation, target_scan};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{ScanMission, TargetKind};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::estimate_zone_cost_in_query;
use crate::sim::movement::ground_pose;
use crate::sim::movement::ground_pose::object_navigation_cell_identity;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::pathfinding::zone::ZoneQueryCell;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::techno_ai::target_scan::greatest_threat_represented_with_bridge_state;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "foot_patrol_tests.rs"]
mod tests;

pub(super) fn mission_patrol(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    let actor = sim.substrate.entities.get(id).expect("Patrol receiver");
    if actor.category().is_unit() {
        let ticks = sim
            .object_type(actor.type_ref(), rules)
            .map_or(0, |t| t.deploy_time_ticks);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .close_door(ticks, sim.session.binary_frame());
        // Unit740B13's harvesting clear is owned by UnitAI, as for Move.
    }
    let range = threat_range(&sim.substrate.entities, &sim.interner, id, rules);
    let limit = (range / 256).wrapping_add(6);
    //4D429D also sets the legacy Techno430 planning hint. Its sole literal
    //reader4DC8C9 belongs to the old WaypointPath producer502160, for which
    //no enabled fresh-skirmish call has been established. That separate
    //legacy planning chain remains outside this handler's represented state.
    let state = sim.substrate.entities.mission(id).unwrap().handler_state();
    match state {
        0 => {
            let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
            let point = ground_pose::object_location(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            let candidate = scan(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &sim.bombs,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.ext_modules,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                id,
                rules,
                ctx,
                point,
            );
            let weapon = target_scan::select_weapon(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                rules,
                id,
                candidate,
                Some(
                    &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                        houses: &sim.houses,
                        bombs: &sim.bombs,
                        occupancy: Some(&sim.substrate.occupancy),
                    },
                ),
            );
            if let Some(candidate) = candidate
                && qualifies(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.spawn_managers,
                    &sim.bombs,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &*sim.team_script_vm,
                    &sim.houses,
                    sim.map.zone_grid.as_ref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.power_states,
                    id,
                    candidate,
                    weapon,
                    None,
                    limit,
                    rules,
                )
            {
                let mut post = object_navigation_cell_identity(
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    sim.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                )
                .expect("Patrol post requires its navigation cell");
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .seldom
                    .patrol_post
                    .take_post(post);
                if cell_bridge(sim.map.resolved_terrain.as_ref(), post)
                    && !should_bridge(
                        &sim.substrate.entities,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        sim.map.resolved_terrain.as_ref(),
                        id,
                        rules,
                    )
                {
                    let Some(found) = bridge_post(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        sim.map.zone_grid.as_ref(),
                        sim.map.path_grid.as_deref(),
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        sim.session.binary_frame(),
                        id,
                        post,
                        rules,
                    ) else {
                        sim.substrate
                            .entities
                            .get_mut(id)
                            .unwrap()
                            .seldom
                            .patrol_post
                            .leave_post();
                        return 60;
                    };
                    post = found;
                    sim.substrate
                        .entities
                        .get_mut(id)
                        .unwrap()
                        .seldom
                        .patrol_post
                        .take_post(post);
                }
                let actor = sim.substrate.entities.get(id).unwrap();
                if actor.archive_target().is_none() {
                    let archive = actor
                        .navigation
                        .nav_queue()
                        .last()
                        .copied()
                        .or(actor.navigation.nav_com())
                        .map(TargetKind::from)
                        .unwrap_or_else(|| cell_target(sim.map.resolved_terrain.as_ref(), post));
                    sim.substrate
                        .entities
                        .get_mut(id)
                        .unwrap()
                        .set_archive_target(Some(archive));
                }
                let _ = sim.assign_destination_represented(id, None, rules, &mut ctx.effects);
                let _ = sim.assign_target_represented(id, Some(candidate), rules, &mut ctx.effects);
                set_state(&mut sim.substrate.entities, id, 1);
            } else {
                let actor = sim.substrate.entities.get(id).unwrap();
                if actor.navigation.nav_com().is_none()
                    || crate::sim::movement::motion_query::is_moving(actor) != Some(true)
                {
                    let delay = idle(&mut sim.substrate.call_follow_ups, id);
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                    return delay;
                }
            }
        }
        1 => {
            let held = sim.substrate.entities.attack_target_of(id);
            let object = held
                .filter(|target| is_object(&sim.substrate.entities, &sim.terrain_objects, *target));
            let weapon = target_scan::select_weapon(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                rules,
                id,
                object,
                Some(
                    &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                        houses: &sim.houses,
                        bombs: &sim.bombs,
                        occupancy: Some(&sim.substrate.occupancy),
                    },
                ),
            );
            if let Some(object) = object {
                if healthy_allied_building_for_engineer(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.house_alliances,
                    id,
                    object,
                    rules,
                ) {
                    let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
                } else if qualifies(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.spawn_managers,
                    &sim.bombs,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &*sim.team_script_vm,
                    &sim.houses,
                    sim.map.zone_grid.as_ref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.power_states,
                    id,
                    object,
                    weapon,
                    Some(post_of(&sim.substrate.entities, id)),
                    limit,
                    rules,
                ) {
                    sim.approach_target(id, rules, ctx.overlay_registry, &mut ctx.effects);
                    if sim.substrate.entities.attack_target_of(id).is_none() {
                        let archive = sim.substrate.entities.get(id).unwrap().archive_target();
                        let _ = sim.assign_destination_represented(
                            id,
                            archive.map(NavTargetRef::from),
                            rules,
                            &mut ctx.effects,
                        );
                        let (actor, mission) =
                            sim.substrate.entities.get_mut_with_mission(id).unwrap();
                        actor.set_archive_target(None);
                        actor.seldom.patrol_post.leave_post();
                        mission.set_handler_state(0);
                        return 45;
                    }
                    return cadence(&sim.substrate, &mut sim.scenario_rng, id, rules);
                }
            }
            //4D465F rereads the raw pointer: an out-of-leash held target
            //does not scan, but an engineer setter which cleared it does.
            if sim.substrate.entities.attack_target_of(id).is_none() {
                let point = post_coords(
                    &sim.substrate.entities,
                    sim.map.resolved_terrain.as_ref(),
                    id,
                );
                let candidate = scan(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &sim.bombs,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &*sim.team_script_vm,
                    &sim.houses,
                    &sim.ext_modules,
                    sim.map.zone_grid.as_ref(),
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.power_states,
                    id,
                    rules,
                    ctx,
                    point,
                );
                let weapon = target_scan::select_weapon(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.house_alliances,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    rules,
                    id,
                    candidate,
                    Some(
                        &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                            houses: &sim.houses,
                            bombs: &sim.bombs,
                            occupancy: Some(&sim.substrate.occupancy),
                        },
                    ),
                );
                if let Some(candidate) = candidate
                    && qualifies(
                        sim.playfield_bounds(),
                        &sim.substrate.occupancy,
                        &sim.substrate.entities,
                        &sim.substrate.spawn_managers,
                        &sim.bombs,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.active_wave_links,
                        &*sim.team_script_vm,
                        &sim.houses,
                        sim.map.zone_grid.as_ref(),
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        &sim.power_states,
                        id,
                        candidate,
                        weapon,
                        Some(post_of(&sim.substrate.entities, id)),
                        limit,
                        rules,
                    )
                {
                    let _ =
                        sim.assign_target_represented(id, Some(candidate), rules, &mut ctx.effects);
                    let _ = sim.assign_destination_represented(id, None, rules, &mut ctx.effects);
                    return 1;
                }
            }
            set_state(&mut sim.substrate.entities, id, 2);
            let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
            let Some(archive) = sim.substrate.entities.get(id).unwrap().archive_target() else {
                set_state(&mut sim.substrate.entities, id, 0);
                let delay = idle(&mut sim.substrate.call_follow_ups, id);
                sim.apply_call_follow_ups(rules, &mut ctx.effects);
                return delay;
            };
            let current = object_navigation_cell_identity(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                id,
                rules,
            )
            .expect("Patrol return navigation cell");
            let current_bridge = should_bridge(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                id,
                rules,
            );
            let terrain = sim
                .map
                .resolved_terrain
                .as_ref()
                .expect("Patrol return map");
            let cells = NativeCellQuery::canonical(terrain);
            let archive_coord = ground_pose::target_get_coords(
                archive,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.terrain_objects,
                Some(&cells),
            )
            .expect("Patrol archive exists");
            let archive_cell = cells.lookup_world(archive_coord.x, archive_coord.y);
            let post = post_of(&sim.substrate.entities, id);
            let post_cost = zone_cost(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                id,
                ZoneQueryCell::Retained(current),
                ZoneQueryCell::Retained(post),
                current_bridge,
                cell_bridge(sim.map.resolved_terrain.as_ref(), post),
                rules,
            );
            let archive_cost = zone_cost(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                id,
                ZoneQueryCell::Retained(current),
                ZoneQueryCell::Retained(archive_cell),
                current_bridge,
                cell_bridge(sim.map.resolved_terrain.as_ref(), archive_cell),
                rules,
            );
            let chosen = if archive_cost <= post_cost {
                archive
            } else {
                cell_target(sim.map.resolved_terrain.as_ref(), post)
            };
            let _ = sim.assign_destination_represented(
                id,
                Some(chosen.into()),
                rules,
                &mut ctx.effects,
            );
            return 1;
        }
        2 => {
            let point = post_coords(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                id,
            );
            let candidate = scan(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &sim.bombs,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.ext_modules,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                id,
                rules,
                ctx,
                point,
            );
            let weapon = target_scan::select_weapon(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                rules,
                id,
                candidate,
                Some(
                    &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                        houses: &sim.houses,
                        bombs: &sim.bombs,
                        occupancy: Some(&sim.substrate.occupancy),
                    },
                ),
            );
            if let Some(candidate) = candidate
                && qualifies(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.spawn_managers,
                    &sim.bombs,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &*sim.team_script_vm,
                    &sim.houses,
                    sim.map.zone_grid.as_ref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.power_states,
                    id,
                    candidate,
                    weapon,
                    Some(post_of(&sim.substrate.entities, id)),
                    limit,
                    rules,
                )
            {
                let _ = sim.assign_target_represented(id, Some(candidate), rules, &mut ctx.effects);
                let _ = sim.assign_destination_represented(id, None, rules, &mut ctx.effects);
                set_state(&mut sim.substrate.entities, id, 1);
            } else if sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .navigation
                .nav_com()
                .is_none()
            {
                let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
                let Some(archive) = sim.substrate.entities.get(id).unwrap().archive_target() else {
                    set_state(&mut sim.substrate.entities, id, 0);
                    let delay = idle(&mut sim.substrate.call_follow_ups, id);
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                    return delay;
                };
                let _ = sim.assign_destination_represented(
                    id,
                    Some(archive.into()),
                    rules,
                    &mut ctx.effects,
                );
                let (actor, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
                actor.set_archive_target(None);
                actor.seldom.patrol_post.leave_post();
                mission.set_handler_state(0);
            }
        }
        3 => {
            if sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .navigation
                .nav_com()
                .is_some()
            {
                set_state(&mut sim.substrate.entities, id, 0);
                return 1;
            }
        }
        _ => {}
    }
    cadence(&sim.substrate, &mut sim.scenario_rng, id, rules)
}

fn post_of(entities: &EntityStore, id: u64) -> NativeCellIdentity {
    entities
        .get(id)
        .unwrap()
        .seldom
        .patrol_post
        .cell()
        .expect("Patrol states1/2 require the retained post")
}

fn post_coords(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> DriveCoord {
    let cells = NativeCellQuery::canonical(terrain.expect("Patrol post map"));
    crate::sim::cell_rect::native_cell_ref(&cells, post_of(entities, id)).get_coords()
}

fn cell_bridge(terrain: Option<&ResolvedTerrainGrid>, cell: NativeCellIdentity) -> bool {
    terrain.expect("Patrol map").native_cell_flags(cell) & 0x100 != 0
}

/// Convert a retained pointer without a Map query. The impossible fixed-stride
/// coordinate(-1,-1) names Dummy even when Dummy's current coordinate is real.
fn cell_target(terrain: Option<&ResolvedTerrainGrid>, cell: NativeCellIdentity) -> TargetKind {
    let (x, y) = match cell {
        NativeCellIdentity::Real(_) => terrain.unwrap().native_cell_coord(cell),
        NativeCellIdentity::Dummy => (-1, -1),
    };
    TargetKind::Cell(x as u16, y as u16)
}

fn is_object(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    target: TargetKind,
) -> bool {
    matches!(target, TargetKind::Entity(id) if entities.contains(id) || terrain_objects.objects().contains_key(&id))
}

/// Each of Mission_Patrol's three scans (`0x004D4314`, `0x004D4686`,
/// `0x004D49A3`) casts its pick to an object (`0x004D4326`, `0x004D4787`,
/// `0x004D49B7`), so a wall cell reads as no candidate.
fn scan(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    point: DriveCoord,
) -> Option<TargetKind> {
    greatest_threat_represented_with_bridge_state(
        playfield_bounds,
        playfield_size_height,
        substrate,
        bombs,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        None,
        power_states,
        rules,
        ctx.overlay_registry,
        id,
        ScanMission::AreaGuard,
        Some([point.x, point.y, point.z]),
        Some(ext_modules),
    )
    .and_then(TargetKind::object_id)
    .map(TargetKind::Entity)
}

fn threat_range(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let actor = entities.get(id).unwrap();
    let object = interner
        .object_type(actor.type_ref(), rules)
        .expect("Patrol type");
    let weapon_range = if crate::sim::combat::threat_range::guard_range_leptons(object, false) == 0
    {
        crate::sim::combat::threat_range::guard_weapon_range(
            actor, object, entities, rules, interner,
        )
    } else {
        0
    };
    crate::sim::combat::threat_range::threat_range_leptons(
        object,
        2,
        weapon_range,
        Some(crate::sim::mission::MissionType::Patrol),
    )
}

/// Virtual+BC with null requester: a tube Foot returns before either ground
/// query; otherwise Object5F6A70 samples +4C then raw Object+9C Location.
fn should_bridge(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let in_tube = entities.active_tube(id).is_some();
    let actor = entities.get(id);
    if actor.is_some_and(|a| a.category().is_foot()) && in_tube {
        return false;
    }
    let navigation = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        NavTargetRef::object(id),
        None,
        rules,
    )
    .expect("Patrol bridge navigation");
    let cells = NativeCellQuery::canonical(terrain.expect("Patrol bridge map"));
    let current = actor.map_or_else(
        || {
            ground_pose::target_get_coords(
                TargetKind::Entity(id),
                entities,
                voxel_anims,
                terrain_objects,
                Some(&cells),
            )
            .expect("Patrol bridge Terrain")
        },
        |actor| ground_pose::position_world_coord(&actor.position),
    );
    ground_pose::navigation_should_be_on_bridge(
        &cells,
        navigation,
        current,
        entities.on_bridge(id),
        false,
    )
    .expect("Patrol bridge ground")
}

fn qualifies(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    candidate: TargetKind,
    weapon: i32,
    post: Option<NativeCellIdentity>,
    limit: i32,
    rules: &RuleSet,
) -> bool {
    if target_scan::can_fire_at(
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        candidate,
        weapon,
    ) {
        return true;
    }
    let TargetKind::Entity(candidate) = candidate else {
        return false;
    };
    let goal = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        NavTargetRef::object(candidate),
        None,
        rules,
    )
    .expect("Patrol candidate navigation");
    let goal = ZoneQueryCell::Copied(((goal.x / 256) as i16, (goal.y / 256) as i16));
    let start = post.map_or_else(
        || {
            let own = navigation_target_coordinate(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                terrain,
                NavTargetRef::object(id),
                None,
                rules,
            )
            .expect("Patrol actor navigation");
            ZoneQueryCell::Copied(((own.x / 256) as i16, (own.y / 256) as i16))
        },
        ZoneQueryCell::Retained,
    );
    let goal_bridge = should_bridge(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        candidate,
        rules,
    );
    let start_bridge = post.map_or_else(
        || {
            should_bridge(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                terrain,
                id,
                rules,
            )
        },
        |post| cell_bridge(terrain, post),
    );
    zone_cost(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        start,
        goal,
        start_bridge,
        goal_bridge,
        rules,
    ) < limit
}

fn zone_cost(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    start: ZoneQueryCell,
    goal: ZoneQueryCell,
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
) -> i32 {
    estimate_zone_cost_in_query(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        start,
        goal,
        start_bridge,
        goal_bridge,
        rules,
        None,
    )
    .expect("Patrol zone-cost topology")
}

fn bridge_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    post: NativeCellIdentity,
    rules: &RuleSet,
) -> Option<NativeCellIdentity> {
    let actor = entities.get(id).unwrap();
    let object = interner
        .object_type(actor.type_ref(), rules)
        .expect("Patrol FNPC type");
    let terrain = resolved_terrain.expect("Patrol FNPC map");
    let seed = terrain.native_cell_coord(post);
    let zone = zone_grid.expect("Patrol FNPC zones").get_zone_id_native(
        terrain,
        (seed.0 as u16, seed.1 as u16),
        object.movement_zone,
        false,
    );
    //GetZoneID can stamp Dummy before FNPC reads the retained seed.
    let seed = terrain.native_cell_coord(post);
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            allow_bridge_cells: false,
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id: zone,
                    movement_zone: object.movement_zone,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0))?;
    Some(NativeCellQuery::canonical(terrain).lookup((found.0 as i16, found.1 as i16)))
}

fn healthy_allied_building_for_engineer(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
) -> bool {
    let actor = entities.get(id).unwrap();
    if !actor.category().is_infantry()
        || !interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|t| t.engineer)
    {
        return false;
    }
    let TargetKind::Entity(target) = target else {
        return false;
    };
    let Some((building, building_core)) = entities
        .get_with_core(target)
        .filter(|(t, _)| t.category().is_structure())
    else {
        return false;
    };
    if !crate::sim::combat::combat_weapon::is_ally_by_object(
        Some(alliances),
        interner,
        actor.owner(),
        building.owner(),
    ) {
        return false;
    }
    let strength = interner
        .object_type(building.type_ref(), rules)
        .expect("Patrol building type")
        .strength;
    building_core
        .health()
        .compare_ratio(strength, rules.general.condition_red)
        == crate::util::native_x87::MaskedX87Ordering::Greater
}

fn set_state(entities: &mut EntityStore, id: u64, state: u32) {
    entities.mission_mut(id).unwrap().set_handler_state(state);
}

/// Enter_Idle_Mode, then state 3 on whatever mission it leaves, left for
/// the world caller in that order ([`CallFollowUp::Idle`],
/// [`CallFollowUp::MissionState`]).
fn idle(call_follow_ups: &mut CallFollowUps, id: u64) -> i32 {
    let notes = &mut *call_follow_ups;
    notes.idle(id);
    notes.push(CallFollowUp::MissionState { id, state: 3 });
    1
}

fn cadence(substrate: &ObjectSubstrate, rng: &mut SimRng, id: u64, rules: &RuleSet) -> i32 {
    Simulation::mission_rate_epilogue_for(&mut *rng, substrate, rules, id, MissionType::Patrol)
}
