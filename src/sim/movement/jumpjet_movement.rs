//! Jumpjet locomotor instance state and the two orders that write it.
//!
//! `JumpjetRuntime` is the locomotor's own persistent block (destination,
//! moving byte, the state field at `+0x50`, flight values). Its orders are
//! `Move_To @ 0x0054B1C0` ([`JumpjetRuntime::move_to`]) and
//! `Stop_Moving @ 0x0054B4D0` ([`JumpjetRuntime::stop_moving`]), for Unit and
//! Infantry owners alike; they reach the owner and the map through
//! [`JumpjetOrderHost`], which the world answers in
//! [`jumpjet_move_to`] and [`jumpjet_stop_moving`].
//! The per-frame flight is the native kernel in `jumpjet_flight`, hosted by
//! `world::jumpjet_cruise`.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/locomotor, sim/movement.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub use vera20k_sim_world::sim::movement::jumpjet_flight;
pub use vera20k_sim_world::sim::movement::jumpjet_state::{
    JumpjetOrderHost, JumpjetRuntime, MoveToOutcome, StopOutcome,
};

use crate::sim::cell_kernel::{WorldCoordinate, cell_center};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::mission::authority::mission_jumpjet_move_to_completion_exact;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_size_diamond;
use crate::util::lepton::lepton_to_cell_packed;
use jumpjet_flight::FlightOwnerKind;

/// How Phobos draws a Jumpjet, and turns its weapon offsets: its
/// `JumpjetLocomotionClass::Draw_Matrix` (vtable slot `0x007ECD8C`) takes the
/// locomotor's own facing, leans a landed body with the cell under its
/// Location and rocks every body, not only a `TiltCrashJumpjet=` one. Phobos
/// asks for that key in the crash spin (`rocking::phobos_stops_crash_spin`).
///
/// A landed body takes its hull's facing here. Phobos' Do_Turn (`0x007ECDB4`)
/// turns the locomotor's along with it. The original's (`0x0054B6E0`), which
/// deployments and team scripts still use here, leaves that one behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpjetStance {
    pub facing: u16,
    /// The cell's slope type, 0 in the air.
    pub slope: u8,
    pub landed: bool,
}

impl JumpjetStance {
    /// `None` for an object off a Jumpjet locomotor. A landed body and one
    /// another object's locomotor lifts take the `hull` facing.
    pub fn of(
        entity: &crate::sim::game_entity::GameEntity,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
        hull: u16,
        frame: u32,
        lift: crate::sim::locomotor_lift_state::LocomotorLift,
    ) -> Option<Self> {
        let jumpjet = entity.locomotor.as_ref()?.jumpjet_runtime()?;
        let landed = jumpjet.phase() == jumpjet_flight::STATE_GROUND;
        let slope = cells.filter(|_| landed).map_or(0, |cells| {
            let [x, y] = super::ground_pose::position_world_xy(&entity.position);
            cells.ground_fields(cells.lookup_world(x, y)).1
        });
        Some(Self {
            facing: if landed || lift.swap_active() {
                hull
            } else {
                jumpjet.flight().facing().current(frame)
            },
            slope,
            landed,
        })
    }

    /// The matrix itself. Only a landed body is kept above the ground it
    /// rocks on; one in the air turns about its own origin.
    pub fn matrix(self, angles: [f32; 2], half_sizes: [f32; 2]) -> glam::Mat4 {
        use crate::map::voxel_pose;
        let step = crate::util::direction_tables::step32_from_facing16(self.facing);
        if !self.landed && voxel_pose::voxel_tilt_applies(angles) {
            return voxel_pose::crash_fly_locomotor_matrix(step, angles);
        }
        let slope = crate::map::voxel_slope::ramp_row(self.slope, true);
        voxel_pose::ground_locomotor_matrix(slope, None, step, angles, half_sizes)
    }
}

pub(crate) fn owner_mission_is_enter(mission: crate::sim::mission::MissionCom) -> bool {
    mission.queued().raw() == 7 || mission.effective().raw() == 7
}

/// Publish `runtime`, the in-progress instance, before an owner call; after
/// the call [`reclaim_owner_runtime`] keeps the instance it left installed.
/// State1's class setter returns at54BB32 before Mark and the phase3 write;
/// State3's tail at54C4FD reads the destination that setter changed. The
/// working value is never an independent destination authority across either
/// call.
pub(crate) fn publish_owner_runtime(entities: &mut EntityStore, id: u64, runtime: &JumpjetRuntime) {
    *entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        .expect("Jumpjet owner call retains its installed instance") = runtime.clone();
}

/// After an owner call [`publish_owner_runtime`] prepared: keep the instance
/// the call left installed. A synchronous receiver can remove the owner or
/// replace its locomotor; then there is no installed Jumpjet to read back and
/// `runtime` stays as it was.
pub(crate) fn reclaim_owner_runtime(entities: &EntityStore, id: u64, runtime: &mut JumpjetRuntime) {
    if let Some(installed) = entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.jumpjet_runtime())
    {
        runtime.clone_from(installed);
    }
}

/// A working copy of `id`'s installed Jumpjet instance for one Process:
/// owner calls publish and reclaim it ([`publish_owner_runtime`]), and
/// [`reinstall_jumpjet_runtime`] puts it back, so the caller cannot commit
/// separate flight fields. `None` without an installed Jumpjet.
pub(crate) fn installed_jumpjet_runtime(entities: &EntityStore, id: u64) -> Option<JumpjetRuntime> {
    Some(
        entities
            .get(id)?
            .locomotor
            .as_ref()?
            .jumpjet_runtime()?
            .clone(),
    )
}

/// Puts back the working copy [`installed_jumpjet_runtime`] took, when the
/// owner still has a Jumpjet installed.
pub(crate) fn reinstall_jumpjet_runtime(
    entities: &mut EntityStore,
    id: u64,
    runtime: JumpjetRuntime,
) {
    if let Some(installed) = entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
    {
        *installed = runtime;
    }
}

/// 54D6D0's arm for an owner that is null or not a Unit (`0x0054D6D9..E7`): 4ACA10
/// ([`super::bump_crush::pick_infantry_sublocation`]) selects the actual raw
/// subcell, then ground height is sampled AGAIN at the returned XY. The
/// second sample matters on slopes. No raw reservation is written here.
pub(crate) fn infantry_destination_coordinate(
    input: DriveCoord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    raw: &crate::sim::occupancy::RawCellOccupationGrid,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
) -> Option<DriveCoord> {
    let (slot, bridge) = super::bump_crush::pick_infantry_sublocation(
        Some(terrain),
        raw,
        occupancy,
        entities,
        rules,
        interner,
        rng,
        input,
    )?;
    let first_ground =
        super::ground_pose::ground_surface_z_at([input.x, input.y], false, Some(terrain), None)?;
    let mut adjusted = super::walk_head::selected_head(input, slot, first_ground, bridge);
    adjusted.z = super::ground_pose::ground_surface_z_at(
        [adjusted.x, adjusted.y],
        false,
        Some(terrain),
        None,
    )?;
    let selected_cell =
        terrain.native_cell_identity(((adjusted.x / 256) as i16, (adjusted.y / 256) as i16));
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    if cells.flags(selected_cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
        adjusted.z = super::ground_pose::deck_surface_z(&cells, selected_cell, adjusted.z);
    }
    Some(adjusted)
}

/// Mutable owner/map receiver for one class order. The raw landing callback
/// and NavCom publication execute before later reads in that same order.
struct WorldOrderHost<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a crate::sim::intern::StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    rng: &'a mut crate::sim::rng::SimRng,
    zone_grid: Option<&'a ZoneGrid>,
    path_grid_slot: &'a Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &'a Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &'a crate::rules::ruleset::RuleSet,
}

impl WorldOrderHost<'_> {
    fn owner(&self) -> &crate::sim::game_entity::GameEntity {
        self.substrate
            .entities
            .get(self.id)
            .expect("Jumpjet order owner exists")
    }
    fn terrain(&self) -> &crate::map::resolved_terrain::ResolvedTerrainGrid {
        self.resolved_terrain
            .as_ref()
            .expect("Jumpjet order map admitted")
    }
    fn search(
        &self,
        seed: (i16, i16),
        passability: crate::sim::find_nearby_cell::PassabilityArgs,
        allow_bridge_cells: bool,
    ) -> Option<(i16, i16)> {
        use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint};
        nearby_passable_cell(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            self.terrain_objects,
            self.zone_grid,
            self.path_grid_slot.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlays,
            self.binary_frame,
            (i32::from(seed.0), i32::from(seed.1)),
            NearbyArgs {
                allow_bridge_cells,
                ..NearbyArgs::plain(passability, NearbyFootprint::SINGLE)
            },
        )
        .filter(|cell| *cell != (0, 0))
        .map(|(x, y)| (x as i16, y as i16))
    }
    fn cell_identity(&self, xy: [i32; 2]) -> crate::map::cell_index::NativeCellIdentity {
        self.terrain()
            .native_cell_identity((lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1])))
    }
}

impl JumpjetOrderHost for WorldOrderHost<'_> {
    fn withdraw_landing(&mut self, destination: DriveCoord) {
        Simulation::object_raw_receiver_at(
            &mut *self.substrate,
            self.path_grid_slot,
            self.resolved_terrain,
            self.id,
            destination,
            false,
            self.rules.ares_form(),
        );
    }
    fn owner_kind(&self) -> FlightOwnerKind {
        FlightOwnerKind::of(self.owner().category())
    }
    /// The owner type's `BalloonHover=` (`TechnoTypeClass+0xD6A`).
    fn balloon_hover(&self) -> bool {
        self.owner().locomotor.as_ref().unwrap().balloon_hover()
    }
    fn mission_is_enter(&self) -> bool {
        owner_mission_is_enter(
            self.substrate
                .entities
                .mission(self.id)
                .unwrap_or_default(),
        )
    }
    /// The owner's Location (`+0x9C`).
    fn location(&self) -> DriveCoord {
        super::ground_pose::position_world_coord(&self.owner().position)
    }
    fn stop_search(&mut self, seed: (i16, i16)) -> Option<(i16, i16)> {
        let locomotor = self.owner().locomotor.as_ref().unwrap();
        let passability = crate::sim::find_nearby_cell::PassabilityArgs {
            speed_type: locomotor.speed_type(),
            required_zone_id: None,
            movement_zone: locomotor.movement_zone(),
            bridge_aware_zone: false,
        };
        self.search(seed, passability, true)
    }
    fn move_search(
        &mut self,
        seed: (i16, i16),
        alt: bool,
        allow_bridge: bool,
    ) -> Option<(i16, i16)> {
        self.search(
            seed,
            crate::sim::find_nearby_cell::PassabilityArgs {
                speed_type: crate::rules::locomotor_type::SpeedType::Hover,
                required_zone_id: None,
                movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
                bridge_aware_zone: alt,
            },
            allow_bridge,
        )
    }
    fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2] {
        let cell = self.terrain().native_cell_coord(self.cell_identity(xy));
        let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
        [x, y]
    }
    fn floor_height(&self, xy: [i32; 2]) -> i32 {
        super::ground_pose::ground_surface_z_at(xy, false, Some(self.terrain()), None).unwrap_or(0)
    }
    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
        self.terrain().native_cell_flags(self.cell_identity(xy)) & 0x100 != 0
    }
    fn bridge_deck_z(&self, xy: [i32; 2], ground: i32) -> Option<i32> {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(self.terrain());
        let cell = self.cell_identity(xy);
        (cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
            .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground))
    }
    fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord> {
        infantry_destination_coordinate(
            centre,
            self.resolved_terrain.as_ref().unwrap(),
            &self.substrate.raw_cell_occupation,
            &self.substrate.occupancy,
            &self.substrate.entities,
            self.rules,
            self.interner,
            &mut *self.rng,
        )
    }
    /// Move_To's store of the reached cell into NavCom (`0x0054B44B`).
    fn set_nav_com(&mut self, destination: DriveCoord) {
        let (x, y) = self
            .terrain()
            .native_cell_coord(self.cell_identity([destination.x, destination.y]));
        let entity = self.substrate.entities.get_mut(self.id).unwrap();
        let note = entity.note_names();
        entity.navigation.store_nav_com(
            Some(crate::sim::components::NavTargetRef::cell(
                x as u16, y as u16,
            )),
            note,
        );
    }
}

impl Simulation {
    /// Work on the installed Jumpjet instance through its owner, for tests:
    /// [`installed_jumpjet_runtime`], `process`, [`reinstall_jumpjet_runtime`].
    #[cfg(test)]
    pub(crate) fn with_jumpjet_process<R>(
        &mut self,
        id: u64,
        process: impl FnOnce(&mut JumpjetRuntime, &mut Simulation) -> R,
    ) -> Option<R> {
        let mut runtime = installed_jumpjet_runtime(&self.substrate.entities, id)?;
        let result = process(&mut runtime, self);
        reinstall_jumpjet_runtime(&mut self.substrate.entities, id, runtime);
        Some(result)
    }
}

/// Foot Limbo's first Limbo calls ILocomotion `+0x9C(0)` (`0x004DB324`):
/// Jumpjet's [`JumpjetRuntime::mark_all_occupation_bits_remove`]. For an
/// infantryman that is what clears his sub-cell: Infantry Mark clears none
/// (`0x0047EAFE`).
pub(crate) fn release_jumpjet_occupation_before_foot_limbo(
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    ares: bool,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if status.in_limbo() {
        return;
    }
    let eligible = entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
    });
    if !eligible {
        return;
    }
    let current = super::ground_pose::position_world_coord(&entity.position);
    let Some(mut runtime) = installed_jumpjet_runtime(&substrate.entities, id) else {
        return;
    };
    runtime.mark_all_occupation_bits_remove(current, |head| {
        Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            head,
            false,
            ares,
        );
    });
    reinstall_jumpjet_runtime(&mut substrate.entities, id, runtime);
}

/// Run one Jumpjet order on a live owner over the world's grids, on a
/// copy of its installed runtime put back when the order returns; the
/// order's landing withdrawal and NavCom writes reach the live world in
/// order. `None` for an owner without a Jumpjet runtime, or a world
/// without a map to search.
fn run_jumpjet_order<R>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    order: impl FnOnce(&mut JumpjetRuntime, &mut WorldOrderHost<'_>) -> R,
) -> Option<R> {
    map_size_diamond(playfield_bounds, playfield_size_height)?;
    resolved_terrain.as_ref()?;
    let mut runtime = substrate
        .entities
        .get(id)?
        .locomotor
        .as_ref()?
        .jumpjet_runtime()?
        .clone();
    let mut host = WorldOrderHost {
        playfield_bounds,
        playfield_size_height,
        substrate: &mut *substrate,
        interner,
        terrain_objects,
        rng: &mut *rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
    };
    let result = order(&mut runtime, &mut host);
    if let Some(installed) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
    {
        *installed = runtime;
    }
    Some(result)
}

/// [`JumpjetRuntime::move_to`] on a Jumpjet owner, then the lift's mission
/// tail.
pub(crate) fn jumpjet_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    request: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<MoveToOutcome> {
    let outcome = run_jumpjet_order(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
        |runtime, host| runtime.move_to(request, host),
    )?;
    if outcome.lifted {
        substrate.entities.get_mut(id)?.clear_landing_for_deploy();
        jumpjet_lift_ends_unload(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            interner,
            houses,
            resolved_terrain.as_ref(),
            binary_frame,
            id,
            rules,
        );
    }
    Some(outcome)
}

/// `Move_To`'s lift tail (`0x0054B479..0x0054B4B1`): an owner whose
/// current mission (`GetCurrentMission`) is Unload queues Guard with
/// `commence_now`, raises the queued-mission bypass `+0xB8` and commences
/// it once ready.
fn jumpjet_lift_ends_unload(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &mut crate::sim::entity_store::EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::sim::mission::authority::LiveReadyInputProvider;
    let unloading = entities.mission(id).is_some_and(|mission| {
        mission.effective().known() == Some(crate::sim::mission::MissionType::Unload)
    });
    if !unloading {
        return;
    }
    let now = binary_frame;
    let _ = mission_jumpjet_move_to_completion_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// [`JumpjetRuntime::stop_moving`] on a Jumpjet owner, with what follows it
/// on the owner: a lift ends an Unload, and a failed search leaves the
/// world the C4 kill of a live owner, after which its destination is
/// cleared ([`jumpjet_failed_stop`]). Answers false only when the
/// world has no map to search; an owner without a Jumpjet locomotor
/// answers true untouched.
pub(crate) fn jumpjet_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    if object_placement_scope_active(object_placement_scope_depth) {
        return true;
    }
    let jumpjet = substrate.entities.get(id).is_some_and(|entity| {
        entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .is_some()
    });
    if !jumpjet {
        return true;
    }
    match run_jumpjet_order(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
        |runtime, host| runtime.stop_moving(host),
    ) {
        None => false,
        Some(StopOutcome::Idle) => true,
        Some(StopOutcome::Retargeted(moved)) => {
            if moved.lifted {
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.clear_landing_for_deploy();
                }
                jumpjet_lift_ends_unload(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &substrate.miners,
                    interner,
                    houses,
                    resolved_terrain.as_ref(),
                    binary_frame,
                    id,
                    rules,
                );
            }
            true
        }
        Some(StopOutcome::SearchFailed) => {
            jumpjet_failed_stop(&substrate.entities, &mut substrate.call_follow_ups, id);
            true
        }
    }
}

/// `Stop_Moving`'s failed search (`0x0054B68F..0x0054B6D3`): a dead owner
/// is left as it is (`0x0054B698`); a live one takes `ReceiveDamage` of
/// its own Health with `C4Warhead=`, ignoring defenses, and then loses its
/// destination (`0x0054B6BC`), which it leaves for the world
/// ([`CallFollowUp::SelfDestruct`](crate::sim::world::CallFollowUp::SelfDestruct)).
fn jumpjet_failed_stop(
    entities: &crate::sim::entity_store::EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(health) = entities.health(id).map(|h| h.current()) else {
        return;
    };
    if health <= 0 {
        return;
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::SelfDestruct {
        id,
        then: crate::sim::world::SelfDestructTail::JumpjetDestination,
    });
}

/// Foot's setter (`0x004D94B0`) after the Infantry setter's prelude, for a
/// Jumpjet infantryman whose admission (`begin_foot_destination`) passed:
/// the NavCom at `0x004D9510`, then the Jumpjet `Move_To` at `0x004D965D`
/// with the coordinate the destination's `+0x4C` answers this mover at
/// `0x004D9628`, then Foot's timer tail (`0x004D96C2`). A Cell answers its
/// own coordinate, an object the one it gives this mover; no route is
/// searched.
pub(super) fn jumpjet_foot_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    requested: crate::sim::components::NavTargetRef,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return false;
    };
    let input = match super::navcom::nav_target_coordinate(
        requested,
        Some(id),
        &substrate.entities,
        &substrate.voxel_anims,
        terrain_objects,
        Some(terrain),
        Some((rules, interner)),
    ) {
        Ok(input) => input,
        Err(cause) => {
            log::debug!("Jumpjet {id} destination refused: {cause}");
            return false;
        }
    };
    let entity = substrate.entities.get_mut(id).expect("selected mover");
    super::navcom::publish_nav_com(entity, requested);
    if jumpjet_move_to(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        input,
        rules,
    )
    .is_none()
    {
        return false;
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        // Infantry51B1D2 returns through Foot4D96C2 after the locomotor's
        // Move_To; the Move_To inside Stop cannot own this.
        super::movement_commands::accept_destination_timing(
            super::DestinationTiming::from_rules(binary_frame, rules),
            entity,
        );
    }
    true
}

#[cfg(all(test, tests_sim_motion))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::sim::{
        entity_store::EntityStore,
        intern::{InternedId, StringInterner},
        occupancy::{OccupancyGrid, RawCellOccupationGrid},
        rng::SimRng,
    };

    /// `0x0054D930` on REMOVE: a grounded owner's receiver runs; an airborne
    /// one's runs only for an admitted landing, whose byte clears either way.
    #[test]
    fn mark_all_occupation_remove_uses_the_retained_landing_head_and_null_gate() {
        let current = DriveCoord {
            x: 2688,
            y: 2688,
            z: 0,
        };
        let destination = DriveCoord {
            x: 3456,
            y: 2944,
            z: 0,
        };
        let mut calls = Vec::new();
        let mut runtime = JumpjetRuntime::default();
        assert!(runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        runtime = runtime
            .with_phase_for_test(4)
            .with_destination_for_test(destination);
        assert!(!runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        runtime = runtime.with_landing_latched_for_test(true);
        assert!(runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        assert!(!runtime.landing_latched());
        runtime = runtime
            .with_destination_for_test(JumpjetRuntime::NULL)
            .with_landing_latched_for_test(true);
        assert!(!runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        assert!(runtime.landing_latched());
        assert_eq!(calls, [current, destination]);
    }

    /// The `jumpjet_coordinates` corpus owner: an Infantry at `(2496, 2624)`
    /// whose searches all answer cell (10,10), or NullCell when failing.
    struct CorpusHost<'a> {
        terrain: &'a ResolvedTerrainGrid,
        raw: &'a RawCellOccupationGrid,
        occupancy: &'a OccupancyGrid,
        entities: &'a EntityStore,
        interner: &'a StringInterner,
        rng: &'a mut SimRng,
        fail: bool,
    }

    impl JumpjetOrderHost for CorpusHost<'_> {
        fn withdraw_landing(&mut self, _destination: DriveCoord) {}
        fn owner_kind(&self) -> FlightOwnerKind {
            FlightOwnerKind::Infantry
        }
        fn balloon_hover(&self) -> bool {
            false
        }
        fn mission_is_enter(&self) -> bool {
            false
        }
        fn location(&self) -> DriveCoord {
            DriveCoord {
                x: 2496,
                y: 2624,
                z: 0,
            }
        }
        fn stop_search(&mut self, _seed: (i16, i16)) -> Option<(i16, i16)> {
            (!self.fail).then_some((10, 10))
        }
        fn move_search(
            &mut self,
            _seed: (i16, i16),
            _alt: bool,
            _allow_bridge: bool,
        ) -> Option<(i16, i16)> {
            (!self.fail).then_some((10, 10))
        }
        fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2] {
            let cell = (lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1]));
            let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
            [x, y]
        }
        fn floor_height(&self, xy: [i32; 2]) -> i32 {
            super::super::ground_pose::ground_surface_z_at(xy, false, Some(self.terrain), None)
                .unwrap_or(0)
        }
        fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
            let cell = self
                .terrain
                .native_cell_identity((lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1])));
            self.terrain.native_cell_flags(cell) & 0x100 != 0
        }
        fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord> {
            infantry_destination_coordinate(
                centre,
                self.terrain,
                self.raw,
                self.occupancy,
                self.entities,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                self.interner,
                self.rng,
            )
        }
        fn set_nav_com(&mut self, _destination: DriveCoord) {}
    }

    /// Parity with `tools/spatial_oracle/jumpjet_coordinates.json`: the
    /// original `Move_To`, `Stop_Moving` (its search supplied, as the corpus
    /// supplies it) and the Infantry placement with its Scenario draws, step by
    /// step.
    #[test]
    fn retained_coordinates_and_placement_match_original_jumpjet_bodies() {
        use serde_json::json;
        let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/jumpjet_coordinates.json",
        ))
        .unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 12);
        for row in rows.as_array().unwrap() {
            let input = &row["input"];
            let mut terrain = ResolvedTerrainGrid::from_cells(
                11,
                11,
                (0..11)
                    .flat_map(|y| {
                        (0..11).map(move |x| {
                            crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false)
                        })
                    })
                    .collect(),
            );
            let c = terrain.cell_mut_for_test(10, 10).unwrap();
            c.level = input["level"].as_u64().unwrap_or(2) as u8;
            c.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
            c.bridge_facts.raw_flags = if input["structural"].as_bool().unwrap_or(false) {
                0x100
            } else {
                0
            };
            let mut raw = RawCellOccupationGrid::default();
            raw.mark_ground_infantry_for_test(
                10,
                10,
                input["ground"].as_u64().unwrap_or(0) as u8,
                InternedId::from_index(0),
            );
            let occupancy = OccupancyGrid::new();
            let entities = EntityStore::new();
            let interner = StringInterner::new();
            let mut rng = SimRng::new(31);
            let current = DriveCoord {
                x: 2496,
                y: 2624,
                z: 0,
            };
            let mut state = JumpjetRuntime::default()
                .with_phase_for_test(input["phase"].as_i64().unwrap_or(0) as i32);
            let snapshot = |state: &JumpjetRuntime| {
                let getter = state.coordinate(current);
                let foot = if getter == JumpjetRuntime::NULL {
                    current
                } else {
                    getter
                };
                let dest = state.destination();
                json!({"destination":[dest.x,dest.y,dest.z],"moving":state.moving(),"phase":state.phase(),"getter":[getter.x,getter.y,getter.z],"foot":[foot.x,foot.y,foot.z]})
            };
            let mut trace = vec![snapshot(&state)];
            for action in input["actions"].as_array().unwrap() {
                let action = action.as_str().unwrap();
                let mut host = CorpusHost {
                    terrain: &terrain,
                    raw: &raw,
                    occupancy: &occupancy,
                    entities: &entities,
                    interner: &interner,
                    rng: &mut rng,
                    fail: action == "stop_fail",
                };
                match action {
                    "move" => {
                        let request = DriveCoord {
                            x: 2688,
                            y: 2688,
                            z: 900,
                        };
                        state.move_to(request, &mut host);
                    }
                    "stop" => {
                        state.stop_moving(&mut host);
                    }
                    "activate" => state.activate(),
                    "null" => {
                        state.move_to(JumpjetRuntime::NULL, &mut host);
                    }
                    // The corpus damage callback is supplied and Health is
                    // positive, so the clear follows the failed search.
                    "stop_fail" => {
                        if state.stop_moving(&mut host) == StopOutcome::SearchFailed {
                            state.clear_failed_stop_destination();
                        }
                    }
                    unknown => panic!("unknown action {unknown}"),
                }
                trace.push(snapshot(&state));
            }
            assert_eq!(json!(trace), row["output"]["trace"], "{input}");
            let logical = rng.logical_view();
            assert_eq!(
                json!([logical.index_a, logical.index_b]),
                row["output"]["random_indices"],
                "{input}"
            );
        }
    }
}
