//! World effects of `AircraftClass::Mission_Move @ 0x004166E0`
//! (`aircraft::move_mission`), run in the aircraft's own dispatch, and of its
//! state 0 search `AircraftClass::Find_Attack_Cell @ 0x00418E20`. Both read
//! live objects and NavCom reservations; the search and the Rate epilogue
//! draw Scenario RNG. Executable witnesses: tools/spatial_oracle/aircraft_move.*.
use super::{FrameEffects, Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::carryall_board_unit;
use crate::sim::aircraft::carryall::carryall_tote_target;
use crate::sim::aircraft::{enter_idle_mode_for, move_mission};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::{ground_pose, motion_query, nav_target_coordinate};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::add_cargo_members;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::aircraft_fire_location::aircraft_cell_free_for_landing;
use crate::sim::world::aircraft_fire_location::aircraft_nav_claims;
use crate::sim::world::aircraft_fire_location::fire_location_center;
use crate::sim::world::fly_landing::foot_land_zone_clear;
use crate::sim::world::fly_orders::aircraft_locomotor_move_to;
use crate::sim::world::lifecycle::object_placement_scope_active;

#[cfg(test)] // shared by test groups
#[path = "aircraft_move_tests.rs"]
pub(crate) mod tests;

/// `Rules+0x1478`, the leptons Find_Attack_Cell searches out to: the
/// RulesClass constructor's 0x2000 (`0x00667235`), which no INI reader
/// writes, so 32 rings.
const ATTACK_CELL_SEARCH_LEPTONS: i32 = 0x2000;

impl Simulation {
    /// One Mission_Move visit of aircraft `id` from `state`: Mission+0xBC and
    /// the frames it returns.
    pub(crate) fn aircraft_move(
        &mut self,
        id: u64,
        state: u8,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> (u8, i32) {
        move_mission::move_visit(
            state,
            &mut WorldMove {
                sim: self,
                id,
                rules,
                effects: effects.reborrow(),
            },
        )
    }

    /// One `Mission_Move_Carryall @ 0x00416D50` visit of the Carryall `id`
    /// from `state` (`aircraft::carryall`): Mission+0xBC and the frames it
    /// returns.
    pub(crate) fn aircraft_move_carryall(
        &mut self,
        id: u64,
        state: u8,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> (u8, i32) {
        crate::sim::aircraft::carryall::move_visit(
            state,
            &mut WorldMove {
                sim: self,
                id,
                rules,
                effects: effects.reborrow(),
            },
        )
    }

    /// `AircraftClass::Find_Attack_Cell @ 0x00418E20`: `target` itself when
    /// it is NULL, or when its landing zone is clear (`IsLandZoneClear`,
    /// vt+0x550) and the cell of its `vt+0x4C` coordinate (no requester) is
    /// free for landing apart from this aircraft (`0x00419B00(.., 0)`).
    /// Otherwise the first cell both admit on rings 0..31 around the cell of
    /// its center (vt+0x48): each ring draws a Scenario `RandomRanged(0, 7)`
    /// start (`0x00418F4F`) and steps its eight directions (`(start + i) <<
    /// 13`, the Walk/Fly polar step), skipping cells outside the playfield
    /// and repeats of the last cell it tried. `target` again when none is.
    ///
    /// Before searching, native preserves `target` during the shared
    /// placement scope or when the shared Team6EC300 predicate finds a
    /// formed action3 waypoint outside the height-aware playfield.
    pub(crate) fn aircraft_find_attack_cell(
        &mut self,
        id: u64,
        target: Option<NavTargetRef>,
        rules: &RuleSet,
    ) -> Option<NavTargetRef> {
        aircraft_find_attack_cell(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            self.object_placement_scope.depth(),
            &mut self.scenario_rng,
            &*self.team_script_vm,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            target,
            rules,
        )
    }
}

/// `AircraftClass::Find_Attack_Cell @ 0x00418E20`: `target` itself when
/// it is NULL, or when its landing zone is clear (`IsLandZoneClear`,
/// vt+0x550) and the cell of its `vt+0x4C` coordinate (no requester) is
/// free for landing apart from this aircraft (`0x00419B00(.., 0)`).
/// Otherwise the first cell both admit on rings 0..31 around the cell of
/// its center (vt+0x48): each ring draws a Scenario `RandomRanged(0, 7)`
/// start (`0x00418F4F`) and steps its eight directions (`(start + i) <<
/// 13`, the Walk/Fly polar step), skipping cells outside the playfield
/// and repeats of the last cell it tried. `target` again when none is.
///
/// Before searching, native preserves `target` during the shared
/// placement scope or when the shared Team6EC300 predicate finds a
/// formed action3 waypoint outside the height-aware playfield.
pub(crate) fn aircraft_find_attack_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    target: Option<NavTargetRef>,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let target = target?;
    if object_placement_scope_active(object_placement_scope_depth)
        || teams.member_team_is_moving_outside_playfield(
            playfield_bounds,
            session,
            resolved_terrain,
            id,
        )
    {
        return Some(target);
    }
    let mut claims = None;
    // The search asks the land zone about every candidate cell, and the
    // live aircraft hold the same reservations throughout it: the search
    // changes nothing, so the set it reads once answers them all.
    let aircraft_claims =
        resolved_terrain.map(|terrain| aircraft_nav_claims(entities, id, terrain));
    if foot_land_zone_clear(
        playfield_bounds,
        occupancy,
        raw_occupation,
        entities,
        spawn_managers,
        voxel_anims,
        interner,
        terrain_objects,
        zone_grid,
        resolved_terrain,
        overlays,
        id,
        target,
        rules,
        aircraft_claims.as_ref(),
    ) {
        let coord = nav_target_coordinate(
            target,
            None,
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            Some((rules, interner)),
        )
        .expect("live Find_Attack_Cell target");
        let cell = ((coord.x / 256) as i16, (coord.y / 256) as i16);
        if aircraft_cell_free_for_landing(
            playfield_bounds,
            occupancy,
            entities,
            spawn_managers,
            interner,
            resolved_terrain,
            id,
            cell,
            false,
            rules,
            &mut claims,
        ) {
            return Some(target);
        }
    }
    let center = fire_location_center(
        entities,
        voxel_anims,
        terrain_objects,
        resolved_terrain,
        target,
    )
    .expect("live Find_Attack_Cell target");
    let center = [
        i32::from((center.x / 256) as i16),
        i32::from((center.y / 256) as i16),
    ];
    for ring in 0..ATTACK_CELL_SEARCH_LEPTONS / 256 {
        let start = rng.next_range_i32_inclusive(0, 7);
        let mut previous = (0, 0);
        for step in 0..8 {
            let [x, y] = crate::util::native_trig::facing_step_world_xy(
                center,
                (start.wrapping_add(step) << 13) as u16,
                ring,
            );
            let candidate = (x as i16, y as i16);
            if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(candidate.0), i32::from(candidate.1)),
                playfield_bounds,
                resolved_terrain,
            ) {
                continue;
            }
            if candidate != previous {
                let cell = resolved_terrain.map_or(candidate, |t| {
                    t.native_cell_coord(t.native_cell_identity(candidate))
                });
                let cell = NavTargetRef::cell(cell.0 as u16, cell.1 as u16);
                if foot_land_zone_clear(
                    playfield_bounds,
                    occupancy,
                    raw_occupation,
                    entities,
                    spawn_managers,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    zone_grid,
                    resolved_terrain,
                    overlays,
                    id,
                    cell,
                    rules,
                    aircraft_claims.as_ref(),
                ) && aircraft_cell_free_for_landing(
                    playfield_bounds,
                    occupancy,
                    entities,
                    spawn_managers,
                    interner,
                    resolved_terrain,
                    id,
                    candidate,
                    false,
                    rules,
                    &mut claims,
                ) {
                    return Some(cell);
                }
            }
            previous = candidate;
        }
    }
    Some(target)
}

/// The cell of the NavCom's `vt+0x4C` coordinate (this aircraft asking),
/// over 256 toward zero, as Mission_Move states 2 and 4 read it.
/// `Mission_Move @ 0x004166E0`'s NavCom (`+0x5A4`) in state 2 (`0x004167CE`) and
/// state 4 (`0x004169CD`).
fn aircraft_nav_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<(i16, i16)> {
    let nav = entities.get(id)?.navigation.nav_com()?;
    let coord = nav_target_coordinate(
        nav,
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )
    .expect("live aircraft NavCom coordinate");
    Some(((coord.x / 256) as i16, (coord.y / 256) as i16))
}

/// Mission_Move's own-cell test: the NavCom's cell is the aircraft's
/// (`vt+0x1B8`, `0x0041BEA0`: its coordinate over 256 toward zero).
pub(crate) fn aircraft_nav_cell_is_own(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let coord = ground_pose::position_world_coord(&entities.get(id).unwrap().position);
    aircraft_nav_cell(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        id,
        rules,
    ) == Some(((coord.x / 256) as i16, (coord.y / 256) as i16))
}

/// Mission_Move's `Is_Cell_Free_For_Landing(NavCom cell, 1)`.
pub(crate) fn aircraft_nav_cell_free(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let cell = aircraft_nav_cell(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        id,
        rules,
    )
    .expect("Mission_Move asks with a NavCom");
    aircraft_cell_free_for_landing(
        playfield_bounds,
        occupancy,
        entities,
        spawn_managers,
        interner,
        terrain,
        id,
        cell,
        true,
        rules,
        &mut None,
    )
}

/// A Mission_Move visit's world.
struct WorldMove<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    effects: FrameEffects<'a>,
}

impl WorldMove<'_> {
    /// The NavCom (`+0x5A4`) that `Mission_Move @ 0x004166E0` reads (`0x004166FB`,
    /// `0x00416769`).
    fn nav(&self) -> Option<NavTargetRef> {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("aircraft dispatch")
            .navigation
            .nav_com()
    }
}

impl move_mission::MoveHost for WorldMove<'_> {
    fn nav_com(&self) -> bool {
        self.nav().is_some()
    }

    fn enter_idle_mode(&mut self) {
        enter_idle_mode_for(self.sim, self.id, self.rules, &mut self.effects);
    }

    fn assign_attack_cell(&mut self) {
        let cell = self
            .sim
            .aircraft_find_attack_cell(self.id, self.nav(), self.rules);
        self.sim
            .assign_aircraft_destination(self.id, cell, self.rules, &mut self.effects);
    }

    fn move_to_nav_com(&mut self) {
        let coord = nav_target_coordinate(
            self.nav().expect("state 1 moves with a NavCom"),
            Some(self.id),
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        )
        .expect("live aircraft NavCom coordinate");
        aircraft_locomotor_move_to(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.sound_events,
            &self.sim.houses,
            self.sim.map.zone_grid.as_ref(),
            &self.sim.map.path_grid,
            &self.sim.map.resolved_terrain,
            self.sim.map.overlay_grid.as_ref(),
            self.id,
            coord,
            self.rules,
        );
    }

    fn is_moving(&mut self) -> bool {
        motion_query::is_moving(self.sim.substrate.entities.get(self.id).unwrap()) == Some(true)
    }

    fn nav_cell_is_own(&mut self) -> bool {
        aircraft_nav_cell_is_own(
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            self.id,
            self.rules,
        )
    }

    fn nav_cell_free(&mut self) -> bool {
        aircraft_nav_cell_free(
            self.sim.playfield_bounds(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.entities,
            &self.sim.substrate.spawn_managers,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            self.id,
            self.rules,
        )
    }

    fn epilogue(&mut self) -> i32 {
        Simulation::mission_rate_epilogue_for(
            &mut self.sim.scenario_rng,
            &self.sim.substrate,
            self.rules,
            self.id,
            MissionType::Move,
        )
    }

    /// Phobos `AircraftClass_Mission_Move_SmoothMoving` (`0x4168C7`,
    /// `0x416A0A`, `Ext/Aircraft/Hooks.cpp`): within
    /// `max(SlowdownDistance / 2, turning radius)` of the NavCom, try the
    /// next planning node; when none is queued, enter idle unless an
    /// AreaGuard mission waits. Returns true when the hook handled the visit.
    fn smooth_move(&mut self) -> bool {
        let Some((entity, core, mission)) = self
            .sim
            .substrate
            .entities
            .get_with_core_and_mission(self.id)
        else {
            return false;
        };
        let Some(object) = self.sim.interner.object_type(entity.type_ref(), self.rules) else {
            return false;
        };
        let extended =
            object.extended_aircraft_missions(self.rules.general.extended_aircraft_missions);
        if !object.airport_bound
            || !object.extended_aircraft_smooth_moving(extended)
            || entity.seldom.airstrike.is_linked()
            || entity.is_mission_only()
            || self.sim.team_script_vm.team_of(self.id).is_some()
        {
            return false;
        }
        let Some(nav) = self.nav() else {
            return false;
        };
        let Some(target) = nav_target_coordinate(
            nav,
            Some(self.id),
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        )
        .ok() else {
            return false;
        };
        let some = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let distance = crate::sim::cell_kernel::native_xy_distance(
            target.x.wrapping_sub(some.x),
            target.y.wrapping_sub(some.y),
        );
        // Phobos `GetTurningRadius`: Speed / abs(ROT in radians), ROT read
        // from PrimaryFacing's raw word (2π/65536 per unit).
        let rot =
            f64::from(core.body_facing().rot_per_frame() as i16) * std::f64::consts::TAU / 65536.0;
        let speed = f64::from(object.speed);
        let turning_radius = if rot.abs() > 1e-10 {
            (speed / rot.abs()) as i32
        } else {
            0
        };
        let threshold = (object.slowdown_distance / 2).max(turning_radius);
        if distance > threshold {
            return false;
        }
        let area_guard_queued = mission.queued().known() == Some(MissionType::AreaGuard);
        if !self.sim.planning_start_actor(self.id, self.rules) && !area_guard_queued {
            enter_idle_mode_for(self.sim, self.id, self.rules, &mut self.effects);
        }
        true
    }
}

impl crate::sim::aircraft::carryall::CarryallMoveHost for WorldMove<'_> {
    fn nav_com(&mut self) -> Option<NavTargetRef> {
        self.nav()
    }

    fn nav_is_unit(&mut self, id: u64) -> bool {
        self.sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == crate::map::entities::EntityCategory::Unit)
    }

    fn enter_idle_mode(&mut self) {
        enter_idle_mode_for(self.sim, self.id, self.rules, &mut self.effects);
    }

    fn tote_target(&mut self) -> Option<u64> {
        carryall_tote_target(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.house_alliances,
            self.id,
            self.rules,
        )
    }

    fn contact(&mut self) -> Option<u64> {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .and_then(|entity| entity.seldom.radio_contacts.slot(0))
    }

    fn transmit_to_contact(
        &mut self,
        message: crate::sim::radio::RadioMessage,
    ) -> crate::sim::radio::RadioResponse {
        crate::sim::radio::transmit_to_contact(
            self.sim,
            self.id,
            message,
            self.rules,
            &mut self.effects,
        )
    }

    fn transmit(
        &mut self,
        message: crate::sim::radio::RadioMessage,
        to: u64,
    ) -> crate::sim::radio::RadioResponse {
        crate::sim::radio::transmit(
            self.sim,
            self.id,
            to,
            message,
            crate::sim::radio::RadioPayload::default(),
            self.rules,
            &mut self.effects,
        )
    }

    fn clear_destination(&mut self) {
        self.sim
            .assign_aircraft_destination(self.id, None, self.rules, &mut self.effects);
    }

    fn assign_attack_cell(&mut self) {
        move_mission::MoveHost::assign_attack_cell(self);
        // `0x00416EE4..0x00416EF5` rereads the team and the NavCom after the
        // destination setter.
        if let Some(team) = self.sim.team_script_vm.team_of(self.id) {
            let target = self.nav().map(crate::sim::combat::TargetKind::from);
            let playfield_bounds = self.sim.playfield_bounds();
            self.sim.team_script_vm.team_assign_mission_target(
                playfield_bounds,
                &self.sim.substrate.occupancy,
                &mut self.sim.substrate.entities,
                &self.sim.substrate.miners,
                &mut self.sim.substrate.call_follow_ups,
                &self.sim.substrate.voxel_anims,
                &self.sim.interner,
                &self.sim.terrain_objects,
                &self.sim.session,
                &self.sim.house_alliances,
                &self.sim.houses,
                self.sim.map.resolved_terrain.as_ref(),
                self.sim.map.overlay_grid.as_ref(),
                team,
                target,
                self.rules,
            );
            self.sim
                .apply_call_follow_ups(self.rules, &mut self.effects);
        }
    }

    fn move_to_nav_center(&mut self) {
        let nav = self.nav().expect("state 1 moves with a NavCom");
        let coord = fire_location_center(
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            nav,
        )
        .expect("live aircraft NavCom coordinate");
        aircraft_locomotor_move_to(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.sound_events,
            &self.sim.houses,
            self.sim.map.zone_grid.as_ref(),
            &self.sim.map.path_grid,
            &self.sim.map.resolved_terrain,
            self.sim.map.overlay_grid.as_ref(),
            self.id,
            coord,
            self.rules,
        );
    }

    fn land_zone_clear(&mut self) -> bool {
        let nav = self.nav().expect("asked with a Cell NavCom");
        foot_land_zone_clear(
            self.sim.playfield_bounds(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities,
            &self.sim.substrate.spawn_managers,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.terrain_objects,
            self.sim.map.zone_grid.as_ref(),
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            self.id,
            nav,
            self.rules,
            None,
        )
    }

    fn descending(&mut self) -> bool {
        crate::sim::movement::air_movement::fly_status(
            self.sim.substrate.entities.get(self.id).unwrap(),
        ) == Some(1)
    }

    fn nav_in_own_cell(&mut self) -> bool {
        let Some(NavTargetRef::Object { id }) = self.nav() else {
            return false;
        };
        let entities = &self.sim.substrate.entities;
        let cell = |id| {
            entities.get(id).map(|entity| {
                let at = ground_pose::position_world_coord(&entity.position);
                ((at.x / 256) as i16, (at.y / 256) as i16)
            })
        };
        cell(id) == cell(self.id)
    }

    fn set_transition_ready(&mut self, ready: bool) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity
                .mission_leaf
                .set_aircraft_transition_ready(u8::from(ready));
        }
    }

    fn is_moving(&mut self) -> bool {
        motion_query::is_moving(self.sim.substrate.entities.get(self.id).unwrap()) == Some(true)
    }

    fn loaded(&mut self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .is_some_and(|entity| entity.passenger_role().passenger_count() != 0)
    }

    fn pending_entry(&mut self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .is_some_and(|entity| entity.pending_entry().is_some())
    }

    fn mark(&mut self, down: bool) {
        if down {
            foot_mark_put(
                self.sim.playfield_bounds(),
                self.sim.object_placement_scope_depth(),
                &mut self.sim.substrate,
                &self.sim.interner,
                &self.sim.session,
                &self.sim.fog,
                &mut self.sim.lifecycle_test_events,
                &mut self.sim.houses,
                &mut self.sim.map.zone_grid,
                &mut self.sim.map.path_grid,
                &self.sim.map.structure_navigation_cells,
                &mut self.sim.map.resolved_terrain,
                &mut self.sim.map.overlay_grid,
                &mut self.sim.power_states,
                &self.sim.trigger_runtime,
                self.id,
                self.rules,
                Some(self.rules.overlay_registry()),
            );
        } else {
            foot_mark_remove(
                self.sim.playfield_bounds(),
                &mut self.sim.substrate,
                &self.sim.interner,
                &mut self.sim.lifecycle_test_events,
                &mut self.sim.map.zone_grid,
                &mut self.sim.map.path_grid,
                &self.sim.map.structure_navigation_cells,
                &mut self.sim.map.resolved_terrain,
                &mut self.sim.map.overlay_grid,
                self.id,
                self.rules,
                Some(self.rules.overlay_registry()),
            );
        }
    }

    fn unload(&mut self) {
        self.sim.carryall_unload(
            self.id,
            self.rules,
            Some(self.rules.overlay_registry()),
            &mut self.effects,
        );
    }

    fn unit_below(&mut self) -> Option<u64> {
        let entity = self.sim.substrate.entities.get(self.id)?;
        let at = ground_pose::position_world_coord(&entity.position);
        let cell = ((at.x / 256) as i16, (at.y / 256) as i16);
        let bridge = self
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .is_some_and(|terrain| {
                terrain.native_cell_flags(terrain.native_cell_identity(cell)) & 0x100 != 0
            });
        let layer = if bridge {
            crate::sim::movement::locomotor::MovementLayer::Bridge
        } else {
            crate::sim::movement::locomotor::MovementLayer::Ground
        };
        self.sim.substrate.occupancy.first_category_on_layer(
            cell.0 as u16,
            cell.1 as u16,
            layer,
            crate::map::entities::EntityCategory::Unit,
            &self.sim.substrate.entities,
        )
    }

    /// State 3's pickup (`0x00417275..0x004172A6`): the Unit's Limbo
    /// (vt+0xD4), [`carryall_board_unit`], then `CargoClass::AddPassenger @
    /// 0x004733A0` into the Carryall's hold, which Limbos the Unit again.
    fn pick_up(&mut self, unit: u64) {
        let mut context = UninitContext::new(self.rules).with_effects(&mut self.effects);
        let _ = self.sim.techno_limbo_with_context(unit, context.reborrow());
        if let Some(size) = carryall_board_unit(
            &mut self.sim.substrate.entities,
            &self.sim.interner,
            unit,
            self.rules,
        ) {
            let _ = self.sim.techno_limbo_with_context(unit, context);
            let _ = add_cargo_members(&mut self.sim.substrate.entities, self.id, &[(unit, size)]);
        }
    }

    fn epilogue(&mut self) -> i32 {
        move_mission::MoveHost::epilogue(self)
    }
}
