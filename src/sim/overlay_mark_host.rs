//! The live Simulation as the CellClass surface of the one
//! `OverlayClass::Mark @ 0x005FC570` port ([`crate::map::overlay_mark`]):
//! the runtime constructor callers (crate validation, meteor ore) and
//! Building's wall arm. Writes go through the OverlayGrid owner and project
//! into the terrain bridge cache; Recalc is the grid's runtime Recalc.
//!
//! The bridge rebuild and the batched ore placement host the same port on
//! their own borrows. The CellAnim constructor here serves every host that
//! reaches it.
//!
//! ## Dependency rules
//! Part of `sim/` — depends on `rules/`, `map/` and other `sim/` modules only.

use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily, BridgeStampSlot};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::overlay_mark::{OverlayCellAnim, OverlayMarkHost};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::anim_class::{AnimConstructorInput, AnimId, AnimSpawnError, AnimWorldCoord};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::cell_rect::{CellPassabilityArgs, canonical_cell_ref, check_cell_passability};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::retain_anim_cell_light;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::pathfinding::zone_incremental::ZoneRepairKind;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::{Simulation, SimulationWallRuntimeHost};
use crate::util::fixed_math::SimFixed;

/// Synchronous failure of the shared runtime Overlay constructor/Mark chain.
/// Earlier writes and native-ID/RNG draws remain. Frame owners stop the
/// timeline; optional action owners report and refuse the failed operation.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeOverlayError {
    #[error("post-map initialization has no populated cell overlay grid")]
    MissingPopulatedGrid,
    #[error(transparent)]
    Tiberium(#[from] crate::rules::overlay_types::TiberiumImageError),
    #[error(transparent)]
    Anim(#[from] AnimSpawnError),
    #[error(transparent)]
    Lifecycle(#[from] crate::sim::world::LoadOverlayLifecycleError),
}

/// Existing ore batching defers only the plain Mark tail's attribute refresh.
/// All structural/CellAnim callbacks and constructor effects stay synchronous.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayRecalc {
    Immediate,
    DeferOrdinary,
}

/// [`OverlayMarkHost`] over the live Simulation. Callers admit a cell of the
/// CellClass array before revealing, so the terrain is present.
pub(crate) struct SimulationMarkHost<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a mut StringInterner,
    terrain_objects: &'a mut TerrainObjectStore,
    ore_growth_config: &'a OreGrowthConfig,
    ore_growth_state: &'a mut OreGrowthState,
    session: &'a ScenarioSession,
    debug_tools: &'a DebugTools,
    rng: &'a mut SimRng,
    native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'a mut LifecycleTestEvents,
    sounds: &'a mut FrameChannel<SimSoundEvent>,
    lighting_sources: &'a mut LightingSources,
    projectiles: &'a mut ProjectileStore,
    waves: &'a mut WaveStore,
    houses: &'a Houses,
    map: &'a mut WorldMap,
    dirty_cells: &'a mut DirtyCells,
    alpha_shapes: &'a mut AlphaShapes,
    /// `None` only for focused crate fixtures that bind CrateRules alone:
    /// they refuse walls and construct no CellAnim.
    rules: &'a RuleSet,
    registry: &'a OverlayTypeRegistry,
    recalc: OverlayRecalc,
}

impl<'a> SimulationMarkHost<'a> {
    pub(crate) fn new(
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        object_placement_scope_depth: u32,
        substrate: &'a mut ObjectSubstrate,
        interner: &'a mut StringInterner,
        terrain_objects: &'a mut TerrainObjectStore,
        ore_growth_config: &'a OreGrowthConfig,
        ore_growth_state: &'a mut OreGrowthState,
        session: &'a ScenarioSession,
        debug_tools: &'a DebugTools,
        rng: &'a mut SimRng,
        native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
        lifecycle_test_events: &'a mut LifecycleTestEvents,
        sounds: &'a mut FrameChannel<SimSoundEvent>,
        lighting_sources: &'a mut LightingSources,
        projectiles: &'a mut ProjectileStore,
        waves: &'a mut WaveStore,
        houses: &'a Houses,
        map: &'a mut WorldMap,
        dirty_cells: &'a mut DirtyCells,
        alpha_shapes: &'a mut AlphaShapes,
        rules: &'a RuleSet,
        registry: &'a OverlayTypeRegistry,
        recalc: OverlayRecalc,
    ) -> Self {
        Self {
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate: &mut *substrate,
            interner: &mut *interner,
            terrain_objects: &mut *terrain_objects,
            ore_growth_config,
            ore_growth_state: &mut *ore_growth_state,
            session,
            debug_tools,
            rng: &mut *rng,
            native_unique_ids_slot: &mut *native_unique_ids_slot,
            lifecycle_test_events: &mut *lifecycle_test_events,
            sounds: &mut *sounds,
            lighting_sources: &mut *lighting_sources,
            projectiles: &mut *projectiles,
            waves: &mut *waves,
            houses,
            map: &mut *map,
            dirty_cells: &mut *dirty_cells,
            alpha_shapes: &mut *alpha_shapes,
            rules,
            registry,
            recalc,
        }
    }

    fn terrain(&self) -> &ResolvedTerrainGrid {
        self.map
            .resolved_terrain
            .as_ref()
            .expect("runtime OverlayClass::Mark reveals on the live CellClass array")
    }

    /// The OverlayGrid coordinate of a real cell.
    fn real_coord(&self, cell: NativeCellIdentity) -> Option<(u16, u16)> {
        match cell {
            NativeCellIdentity::Real(_) => {
                let (x, y) = self.terrain().native_cell_coord(cell);
                Some((x as u16, y as u16))
            }
            NativeCellIdentity::Dummy => None,
        }
    }

    /// The borrow-split wall observer over this Simulation's live owners.
    fn with_wall_host<R>(
        &mut self,
        apply: impl FnOnce(
            &mut crate::sim::overlay_grid::OverlayGrid,
            &mut ResolvedTerrainGrid,
            &mut SimulationWallRuntimeHost<'_>,
        ) -> R,
    ) -> Option<R> {
        let playfield_bounds = self.playfield_bounds;
        let mut host = SimulationWallRuntimeHost {
            buildings: self.substrate.wall_buildings(self.interner, self.rules),
            dirty_cells: &mut *self.dirty_cells,
            zone_grid: &mut self.map.zone_grid,
            path_grid: &mut self.map.path_grid,
            bridge_state: self.map.bridge_state.as_ref(),
            playfield_bounds,
        };
        let (Some(grid), Some(terrain)) = (
            self.map.overlay_grid.as_mut(),
            self.map.resolved_terrain.as_mut(),
        ) else {
            return None;
        };
        Some(apply(grid, terrain, &mut host))
    }
}

impl OverlayMarkHost for SimulationMarkHost<'_> {
    type Error = RuntimeOverlayError;
    type CellAnim = OverlayCellAnimHandle;

    fn tiberium_error(error: crate::rules::overlay_types::TiberiumImageError) -> Self::Error {
        error.into()
    }

    fn cell(&mut self, coord: (i16, i16)) -> NativeCellIdentity {
        self.terrain().native_cell_identity(coord)
    }

    fn coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
        self.terrain().native_cell_coord(cell)
    }

    fn in_bounds(&mut self, coord: (i16, i16)) -> Result<bool, RuntimeOverlayError> {
        Ok(map_cell_in_bounds(
            self.playfield_bounds,
            self.playfield_size_height,
            coord,
        ))
    }

    fn slope(&self, cell: NativeCellIdentity) -> u8 {
        self.terrain().native_cell_ground_fields(cell).1
    }

    fn identity(&self, cell: NativeCellIdentity) -> i32 {
        match self.real_coord(cell) {
            Some((x, y)) => self
                .map
                .overlay_grid
                .as_ref()
                .and_then(|grid| grid.cell(x, y).overlay_id)
                .map_or(crate::map::overlay_mark::NO_OVERLAY, i32::from),
            None => {
                self.terrain()
                    .shared_cell_dummy()
                    .overlay_identity_state()
                    .0
            }
        }
    }

    fn data(&self, cell: NativeCellIdentity) -> u8 {
        match self.real_coord(cell) {
            Some((x, y)) => self
                .map
                .overlay_grid
                .as_ref()
                .map_or(0, |grid| grid.cell(x, y).overlay_data),
            None => {
                self.terrain()
                    .shared_cell_dummy()
                    .overlay_identity_state()
                    .1
            }
        }
    }

    fn write_identity(
        &mut self,
        cell: NativeCellIdentity,
        overlay_id: OverlayId,
    ) -> Result<(), RuntimeOverlayError> {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let (Some(grid), Some(terrain)) = (
                    self.map.overlay_grid.as_mut(),
                    self.map.resolved_terrain.as_mut(),
                ) {
                    grid.write_mark_identity(Some(terrain), self.registry, x, y, overlay_id);
                }
            }
            None => self
                .terrain()
                .shared_cell_dummy()
                .write_overlay_identity(i32::from(overlay_id)),
        }
        Ok(())
    }

    fn write_data(
        &mut self,
        cell: NativeCellIdentity,
        data: u8,
    ) -> Result<(), RuntimeOverlayError> {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let Some(grid) = self.map.overlay_grid.as_mut() {
                    grid.write_cell_data(x, y, data);
                }
            }
            None => self.terrain().shared_cell_dummy().write_overlay_state(data),
        }
        Ok(())
    }

    fn scenario_init(&self) -> bool {
        object_placement_scope_active(self.object_placement_scope_depth)
    }

    fn next_scenario_raw(&mut self) -> u32 {
        self.rng.next_u32()
    }

    fn passable(
        &mut self,
        cell: NativeCellIdentity,
        speed: SpeedType,
        ignore_occupants: bool,
    ) -> Result<bool, RuntimeOverlayError> {
        Ok(mark_cell_passable(
            &self.substrate.raw_cell_occupation,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            cell,
            speed,
            ignore_occupants,
        ))
    }

    fn set_bridge_direction(
        &mut self,
        anchor: NativeCellIdentity,
        family: BridgeStampFamily,
        direction: u8,
    ) -> Result<(), RuntimeOverlayError> {
        let (x, y) = self.coord(anchor);
        let stamp = BridgeFlagStamp::new((x as u16, y as u16), direction, true);
        let Some(slots) = stamp.slots() else {
            return Ok(());
        };
        // `0x0047E040`/`0x0047E470` store the data byte on these four visits,
        // with its radar-dirty event, before the flag transaction; a miss
        // writes the shared dummy, which ends on the setter's final visit.
        let data = crate::map::bridge_facts::bridge_setter_state(direction);
        for (slot, coord) in slots {
            if !matches!(
                slot,
                BridgeStampSlot::Anchor
                    | BridgeStampSlot::Forward1
                    | BridgeStampSlot::Forward2
                    | BridgeStampSlot::Opposite
            ) {
                continue;
            }
            let Some((x, y)) = coord else {
                continue;
            };
            let target = self.cell((x as i16, y as i16));
            match self.real_coord(target) {
                Some((rx, ry)) => {
                    if let Some(grid) = self.map.overlay_grid.as_mut() {
                        grid.write_crate_mark_data_field(rx, ry, data);
                    }
                }
                None => self.terrain().shared_cell_dummy().write_overlay_state(data),
            }
        }
        Simulation::apply_runtime_bridge_mark_stamp(
            &mut self.map.resolved_terrain,
            &mut self.map.real_cell_bridge_flags_0x1180,
            stamp,
            family,
        );
        Ok(())
    }

    fn wall_clear_to_build(
        &mut self,
        anchor: NativeCellIdentity,
    ) -> Result<bool, RuntimeOverlayError> {
        let rules = self.rules;
        let cells = NativeCellQuery::canonical(self.terrain());
        Ok(crate::sim::build_site::is_clear_to_build(
            self.playfield_bounds,
            self.object_placement_scope_depth,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &*self.interner,
            &*self.terrain_objects,
            self.session,
            self.debug_tools,
            self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            Some(self.registry),
            anchor,
            Some(SpeedType::Track),
            None,
            None,
            Some(&cells),
            None,
        ))
    }

    fn wall_cleanup(&mut self, anchor: NativeCellIdentity) -> Result<(), RuntimeOverlayError> {
        let registry = self.registry;
        self.with_wall_host(|grid, terrain, host| {
            let target = crate::sim::overlay_grid::WallPointerTarget::from_cell(terrain, anchor);
            crate::sim::overlay_grid::refresh_wall_connections(
                grid, registry, terrain, target, host,
            );
        });
        Ok(())
    }

    fn merge_wall_zones(&mut self, anchor: NativeCellIdentity) -> Result<(), RuntimeOverlayError> {
        let (x, y) = self.coord(anchor);
        self.with_wall_host(|grid, terrain, host| {
            use crate::sim::overlay_grid::WallDamageTransactionHost;
            host.navigation_step(
                terrain,
                grid,
                (x as u16, y as u16),
                false,
                ZoneRepairKind::MergeAdjacent,
            );
        });
        Ok(())
    }

    fn increment_wall_neighbor_count(
        &mut self,
        cell: NativeCellIdentity,
    ) -> Result<(), RuntimeOverlayError> {
        if let (Some(grid), Some(terrain)) = (
            self.map.overlay_grid.as_mut(),
            self.map.resolved_terrain.as_ref(),
        ) {
            grid.increment_retained_wall_neighbor_count(terrain, cell);
        }
        Ok(())
    }

    fn spawn_cell_anim(
        &mut self,
        request: OverlayCellAnim<'_>,
    ) -> Result<Self::CellAnim, RuntimeOverlayError> {
        let rules = self.rules;
        let ground = OverlayCellAnimGround::read(self.terrain(), &request);
        Ok(construct_overlay_cell_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            rules,
            request,
            ground,
            AnimConstructorInput::Runtime,
            Some(self.houses),
        )?)
    }

    fn tint_cell_anim(
        &mut self,
        anim: Self::CellAnim,
        tiberium: crate::rules::tiberium_type::TiberiumTypeId,
    ) {
        tint_overlay_cell_anim(
            &mut self.substrate.anims,
            &mut *self.lighting_sources,
            self.rules,
            anim,
            tiberium,
        );
    }

    fn recalc(&mut self, cell: NativeCellIdentity) -> Result<(), RuntimeOverlayError> {
        // The shared dummy's derived attributes are not modeled.
        if let Some((x, y)) = self.real_coord(cell)
            && let (Some(grid), Some(terrain)) = (
                self.map.overlay_grid.as_mut(),
                self.map.resolved_terrain.as_mut(),
            )
        {
            grid.recalculate_runtime_cell(terrain, self.registry, (x, y));
        }
        Ok(())
    }

    fn recalc_ordinary(&mut self, cell: NativeCellIdentity) -> Result<(), RuntimeOverlayError> {
        if self.recalc == OverlayRecalc::Immediate {
            return self.recalc(cell);
        }
        // The batch projects this cell (`recalculate_deferred_cell`); Mark's
        // Recalc (`0x005FD200`) still reads its CliffBack neighbours here.
        if let Some(coord) = self.real_coord(cell)
            && let Some(terrain) = self.map.resolved_terrain.as_ref()
        {
            terrain.read_cliff_back_neighbours(coord, self.registry.cliff_back_impassability());
        }
        Ok(())
    }
}

/// `OverlayClass::Mark`'s `CellClass::CheckCellPassability @ 0x004834A0`
/// on a live Simulation cell.
pub(crate) fn mark_cell_passable(
    raw_occupation: &RawCellOccupationGrid,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    cell: NativeCellIdentity,
    speed: SpeedType,
    ignore_occupants: bool,
) -> bool {
    let terrain =
        resolved_terrain.expect("runtime OverlayClass::Mark reveals on the live CellClass array");
    check_cell_passability(
        &canonical_cell_ref(terrain, cell),
        mark_passability_args(speed, ignore_occupants),
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits()
}

/// `OverlayClass::Mark`'s arguments to `CellClass::CheckCellPassability @
/// 0x004834A0`: `(speed, ignore, ignore, -1, 0, -1, 1)`. The water crate pushes
/// them at `0x005FD001..0x005FD008` and ordinary admission at
/// `0x005FD03D..0x005FD049`; both share the `CALL` at `0x005FD00C` (`JNZ` at
/// `0x005FD04D`), except TIB01, whose own `CALL` at `0x005FD04F` precedes the
/// slope recheck. The other crate images call at `0x005FD070`.
pub(crate) fn mark_passability_args(
    speed: SpeedType,
    ignore_occupants: bool,
) -> CellPassabilityArgs {
    CellPassabilityArgs {
        speed_type: speed,
        ignore_infantry: ignore_occupants,
        ignore_vehicles: ignore_occupants,
        zone: None,
        movement_zone: MovementZone::Normal,
        level: None,
        is_bridge: true,
    }
}

/// The CellClass inputs of an Overlay's CellAnim, read from the CellClass
/// array its Mark ran on: `MapClass @ 0x00578080`'s ground height at the
/// Overlay's Location and the identity of the original Mark cell, whose
/// retained `+0x10A` intensity is sampled in the lighting transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OverlayCellAnimGround {
    z: i32,
    cell: Option<(u16, u16)>,
}

/// The new Anim and the original Mark cell, retained only until the caller
/// finishes the post-construction tint block. The Anim store owns the object.
pub(crate) struct OverlayCellAnimHandle {
    id: AnimId,
    cell: Option<(u16, u16)>,
}

impl OverlayCellAnimGround {
    pub(crate) fn read(terrain: &ResolvedTerrainGrid, request: &OverlayCellAnim<'_>) -> Self {
        let z = crate::sim::movement::ground_pose::query_ground_height(
            &NativeCellQuery::canonical(terrain),
            crate::sim::components::DriveCoord {
                x: request.location[0],
                y: request.location[1],
                z: request.location[2],
            },
        )
        .unwrap_or(0);
        Self {
            z,
            cell: match request.cell {
                NativeCellIdentity::Real(_) => {
                    let (x, y) = terrain.native_cell_coord(request.cell);
                    Some((x as u16, y as u16))
                }
                NativeCellIdentity::Dummy => None,
            },
        }
    }
}

impl Simulation {
    /// `OverlayClass::Mark @ 0x005FD124..0x005FD1F4`: construct the CellAnim
    /// at the Overlay's Location plus `0x180` on the ground height
    /// `MapClass @ 0x00578080` reports at the Location, with `(0, 1, 0x600,
    /// 0, 0)`, including delay-zero Start. Mark performs its live-cell
    /// classification only after this call. Source: original instructions.
    pub(crate) fn construct_overlay_cell_anim(
        &mut self,
        rules: &RuleSet,
        request: OverlayCellAnim<'_>,
        ground: OverlayCellAnimGround,
        constructor: AnimConstructorInput,
    ) -> Result<OverlayCellAnimHandle, AnimSpawnError> {
        construct_overlay_cell_anim(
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
            request,
            ground,
            constructor,
            Some(&self.houses),
        )
    }
}

/// `OverlayClass::Mark @ 0x005FD124..0x005FD1F4`: construct the CellAnim
/// at the Overlay's Location plus `0x180` on the ground height
/// `MapClass @ 0x00578080` reports at the Location, with `(0, 1, 0x600,
/// 0, 0)`, including delay-zero Start. Mark performs its live-cell
/// classification only after this call. Source: original instructions.
pub(crate) fn construct_overlay_cell_anim(
    object_placement_scope_depth: u32,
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
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    request: OverlayCellAnim<'_>,
    ground: OverlayCellAnimGround,
    constructor: AnimConstructorInput,
    houses: Option<&Houses>,
) -> Result<OverlayCellAnimHandle, AnimSpawnError> {
    let [x, y] = request.anim_xy;
    let ground_z = ground.z;
    let type_name = interner.intern(request.anim);
    let mut descriptor = crate::sim::components::AnimClassSpawnDescriptor::new(
        type_name,
        (x / 256) as u16,
        (y / 256) as u16,
        SimFixed::from_num(0),
        SimFixed::from_num(0),
        0,
    );
    descriptor.delay = 0;
    descriptor.loop_count = 1;
    descriptor.draw_flags = 0x600;
    descriptor.z_adjust = 0;
    descriptor.reverse = false;
    let anim_id = spawn_anim_at_world_with_constructor(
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
        descriptor,
        AnimWorldCoord { x, y, z: ground_z },
        constructor,
        houses,
    )?;
    Ok(OverlayCellAnimHandle {
        id: anim_id,
        cell: ground.cell,
    })
}

/// Mark5FD1C5..5FD1F4: apply the post-Start class's Color and the original
/// cell's retained intensity, independently of depth. The shared Mark
/// owner has already classified the current cell after construction.
pub(crate) fn tint_overlay_cell_anim(
    anims: &mut AnimStore,
    lighting_sources: &mut LightingSources,
    rules: &RuleSet,
    anim: OverlayCellAnimHandle,
    tiberium: crate::rules::tiberium_type::TiberiumTypeId,
) {
    let Some(tiberium) = rules.tiberium_types.get(tiberium) else {
        return;
    };
    let remap_color = u8::try_from(tiberium.color_scheme() / 2)
        .ok()
        .map(crate::rules::house_colors::HouseColorIndex);
    if let Some(color) = remap_color {
        assert!(anims.set_anim_remap(
            anim.id,
            crate::sim::anim_class::AnimRemap::ColorScheme(color),
        ));
    }
    retain_anim_cell_light(lighting_sources, anim.id, anim.cell);
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// The Mark body alone at a cell's center, outside any constructor or
    /// Unlimbo: fixtures that stamp an Overlay through the production owner.
    pub fn mark_overlay_for_test(
        &mut self,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
        overlay_id: OverlayId,
    ) -> crate::map::overlay_mark::OverlayMarkOutcome {
        use crate::map::overlay_mark::{MarkCrateImages, OverlayMarkRequest, mark_overlay};
        let request = OverlayMarkRequest {
            overlay_id,
            flags: registry
                .flags(overlay_id)
                .expect("a registered Overlay type"),
            cell: (cell.0 as i16, cell.1 as i16),
            location: [
                i32::from(cell.0).wrapping_mul(256).wrapping_add(128),
                i32::from(cell.1).wrapping_mul(256).wrapping_add(128),
                0,
            ],
            registry,
            tiberium_types: Some(&rules.tiberium_types),
            crate_images: MarkCrateImages::resolve(&rules.crate_rules, registry),
        };
        match mark_overlay(
            &mut SimulationMarkHost::new(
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
                registry,
                OverlayRecalc::Immediate,
            ),
            &request,
        ) {
            Ok(outcome) => outcome,
            Err(error) => panic!("fixture Overlay Mark failed: {error}"),
        }
    }
}
