//! Read-only live-world fact adapter for behavior-3 Spark collision.
//!
//! The adapter mirrors the native query order without borrowing mutable
//! simulation state or consuming RNG. It returns an owned fact bundle so the
//! Spark owner can release all world borrows before advancing the Scenario RNG.

use glam::IVec3;
use thiserror::Error;

use super::spark::{
    SparkCollisionFacts, SparkKernelError, SparkMotionStep, bridge_collision_kind,
    classify_collision_kind, in_contact_band,
};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::voxel_slope::slope_matrix;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback_leptons};
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::entity_store::EntityStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{corrected_deck_z, z_at_height};
use crate::sim::movement::locomotor::MovementLayer;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::occupancy::OccupancyGrid;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::world::Simulation;
use crate::util::lepton::{UnsupportedGroundSlope, ground_height_leptons};
use crate::util::native_x87::NativeF32Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SparkWorldError {
    #[error("Spark collision requires resolved terrain")]
    MissingTerrain,
    #[error("Spark collision requires the mutable overlay grid")]
    MissingOverlayGrid,
    #[error("overlay state is unavailable at canonical cell ({rx}, {ry})")]
    UnavailableOverlayCell { rx: u16, ry: u16 },
    #[error("slope type {0} is outside the verified 0..=20 table")]
    UnsupportedSlope(u8),
    #[error("cell occupancy references missing entity {0}")]
    MissingOccupantEntity(u64),
    #[error("building entity {0} has no resolved ObjectType")]
    MissingObjectType(u64),
    #[error("building entity {0} needs unmodelled LaserFence connectivity state")]
    UnsupportedLaserFence(u64),
    #[error(transparent)]
    Kernel(#[from] SparkKernelError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SparkCellSelectionRole {
    Ground,
    Cell,
    Slope,
}

#[derive(Debug, Clone)]
struct SelectedSparkCell<'a> {
    role: SparkCellSelectionRole,
    cell: CellRef<'a>,
}

// gamemd-derived: MapClass::Get_CellClass_At_Coord @ 0x00565730 uses the
// fixed-512 real-or-shared-dummy selection and stamps a miss before continuing.
fn select_cell<'a>(
    terrain: &'a ResolvedTerrainGrid,
    role: SparkCellSelectionRole,
    world_x: i32,
    world_y: i32,
) -> SelectedSparkCell<'a> {
    SelectedSparkCell {
        role,
        cell: get_cellclass_fallback_leptons(Some(terrain), world_x, world_y),
    }
}

// gamemd-derived: CellClass::GetGroundHeight @ 0x00578080 evaluates the real
// or shared-dummy CellClass selected for the original world coordinate.
fn ground_height_for_selection(
    selection: &SelectedSparkCell<'_>,
    world_x: i32,
    world_y: i32,
) -> Result<i32, SparkWorldError> {
    debug_assert_eq!(selection.role, SparkCellSelectionRole::Ground);
    let (level, slope_type) = match &selection.cell {
        CellRef::Real(cell) => (cell.level, cell.slope_type),
        CellRef::Dummy { cell } => {
            let snapshot = cell.snapshot();
            (snapshot.level as u8, snapshot.slope_type)
        }
    };
    ground_height_leptons(level, slope_type, world_x, world_y)
        .map_err(|UnsupportedGroundSlope(slope)| SparkWorldError::UnsupportedSlope(slope))
}

/// Constructor-only terrain query. Missing terrain retains the pre-existing
/// no-floor policy; with terrain present, a native miss returns the live dummy
/// and therefore still produces a ground height.
///
/// gamemd-derived: ParticleClass::Constructor @ 0x0062B5E0 calls
/// CellClass::GetGroundHeight @ 0x00578080 once for the comparison and again
/// only when the input Z is at or below the first result.
pub(super) fn constructor_ground_height(
    terrain: Option<&ResolvedTerrainGrid>,
    world_x: i32,
    world_y: i32,
) -> Result<Option<i32>, SparkWorldError> {
    let Some(terrain) = terrain else {
        return Ok(None);
    };
    let selected = select_cell(terrain, SparkCellSelectionRole::Ground, world_x, world_y);
    ground_height_for_selection(&selected, world_x, world_y).map(Some)
}

fn selected_bridge_z(
    terrain: &ResolvedTerrainGrid,
    cell: &SelectedSparkCell<'_>,
    ground: i32,
) -> i32 {
    let fixed_deck = match &cell.cell {
        CellRef::Real(cell) => terrain
            .native_fixed_cell_index(cell.rx as i16, cell.ry as i16)
            .and_then(|idx| corrected_deck_z(terrain, NativeCellIdentity::Real(idx))),
        CellRef::Dummy { .. } => None,
    };
    fixed_deck.unwrap_or_else(|| z_at_height(ground, 0, true))
}

/// SmokeMove62D3F0 queries the OLD cell and reads ground only if that
/// selected real/dummy cell has a live structural bridge. No overlay lookup.
/// Without terrain (fixtures) there is no deck.
pub(super) fn smoke_bridge_deck(
    terrain: Option<&ResolvedTerrainGrid>,
    coords: IVec3,
) -> Result<Option<i32>, SparkWorldError> {
    let Some(terrain) = terrain else {
        return Ok(None);
    };
    let cell = select_cell(terrain, SparkCellSelectionRole::Cell, coords.x, coords.y);
    if !SparkCollisionWorld::live_structural_bridge(&cell)? {
        return Ok(None);
    }
    let ground = select_cell(terrain, SparkCellSelectionRole::Ground, coords.x, coords.y);
    let ground_z = ground_height_for_selection(&ground, coords.x, coords.y)?;
    Ok(Some(selected_bridge_z(terrain, &cell, ground_z)))
}

/// Concrete read-only view over the live simulation state Spark collision reads.
pub struct SparkCollisionWorld<'a> {
    occupancy: &'a crate::sim::occupancy::OccupancyGrid,
    entities: &'a crate::sim::entity_store::EntityStore,
    interner: &'a crate::sim::intern::StringInterner,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    rules: &'a RuleSet,
}

/// Selector calls in order: `(role, world x, world y)`.
#[cfg(any(test, feature = "test-support"))]
type SparkSelectionTranscript = Vec<(SparkCellSelectionRole, i32, i32)>;

impl<'a> SparkCollisionWorld<'a> {
    pub fn new(
        occupancy: &'a crate::sim::occupancy::OccupancyGrid,
        entities: &'a crate::sim::entity_store::EntityStore,
        interner: &'a crate::sim::intern::StringInterner,
        terrain: Option<&'a ResolvedTerrainGrid>,
        overlays: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
        rules: &'a RuleSet,
    ) -> Result<Self, SparkWorldError> {
        if terrain.is_none() {
            return Err(SparkWorldError::MissingTerrain);
        }
        Ok(Self {
            occupancy,
            entities,
            interner,
            terrain,
            overlays,
            rules,
        })
    }

    /// Gather every native collision input before the owner borrows mutable RNG.
    pub fn query(&self, motion: SparkMotionStep) -> Result<SparkCollisionFacts, SparkWorldError> {
        let terrain = self.terrain.ok_or(SparkWorldError::MissingTerrain)?;
        self.query_with_selector(motion, |role, x, y| select_cell(terrain, role, x, y))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn query_with_transcript(
        &self,
        motion: SparkMotionStep,
    ) -> Result<(SparkCollisionFacts, SparkSelectionTranscript), SparkWorldError> {
        let terrain = self.terrain.ok_or(SparkWorldError::MissingTerrain)?;
        let mut transcript = Vec::new();
        let facts = self.query_with_selector(motion, |role, x, y| {
            transcript.push((role, x, y));
            select_cell(terrain, role, x, y)
        })?;
        Ok((facts, transcript))
    }

    fn query_with_selector<F>(
        &self,
        motion: SparkMotionStep,
        mut select: F,
    ) -> Result<SparkCollisionFacts, SparkWorldError>
    where
        F: FnMut(SparkCellSelectionRole, i32, i32) -> SelectedSparkCell<'a>,
    {
        // gamemd-derived: behavior-3 ParticleClass AI @ 0x0062C6E0 orders
        // candidate ground, candidate cell, conditional old cell, gated
        // building/wall, then a collision-only candidate slope selection.
        let candidate_ground = select(
            SparkCellSelectionRole::Ground,
            motion.candidate_coords.x,
            motion.candidate_coords.y,
        );
        let ground_z = ground_height_for_selection(
            &candidate_ground,
            motion.candidate_coords.x,
            motion.candidate_coords.y,
        )?;

        let candidate_cell = select(
            SparkCellSelectionRole::Cell,
            motion.candidate_coords.x,
            motion.candidate_coords.y,
        );
        let terrain = self.terrain.ok_or(SparkWorldError::MissingTerrain)?;
        let bridge_z = Self::bridge_crossing_plane(terrain, &candidate_cell, ground_z, || {
            select(
                SparkCellSelectionRole::Cell,
                motion.old_coords.x,
                motion.old_coords.y,
            )
        })?;
        let bridge_kind = bridge_collision_kind(motion, bridge_z);
        let mut accepted_building = false;
        let mut wall_overlay_id = None;
        if bridge_kind.is_none() && in_contact_band(motion, ground_z)? {
            // 62C88A tests the Building pointer before either exclusion. A
            // nonnull excluded Building does not fall through to480510.
            match self.building_collision_for_selection(&candidate_cell)? {
                Some(accepted) => accepted_building = accepted,
                None => wall_overlay_id = self.wall_overlay_for_selection(&candidate_cell)?,
            }
        }

        let mut facts = SparkCollisionFacts {
            ground_z,
            slope_matrix: None,
            bridge_z,
            accepted_building,
            wall_overlay_id,
        };
        if classify_collision_kind(motion, facts)?.is_some() {
            let candidate_slope = select(
                SparkCellSelectionRole::Slope,
                motion.candidate_coords.x,
                motion.candidate_coords.y,
            );
            facts.slope_matrix = Some(self.slope_matrix_for_selection(&candidate_slope)?);
        }
        Ok(facts)
    }

    /// The stock and Ares Spark branches prefer the candidate cell and read
    /// the old cell only if the candidate does not have a structural bridge.
    /// For both, the legacy plane is still based on the candidate floor.
    fn bridge_crossing_plane(
        terrain: &ResolvedTerrainGrid,
        candidate_cell: &SelectedSparkCell<'a>,
        ground_z: i32,
        select_old_cell: impl FnOnce() -> SelectedSparkCell<'a>,
    ) -> Result<Option<i32>, SparkWorldError> {
        if Self::live_structural_bridge(candidate_cell)? {
            return Ok(Some(selected_bridge_z(terrain, candidate_cell, ground_z)));
        }
        let old_cell = select_old_cell();
        Ok(Self::live_structural_bridge(&old_cell)?
            .then(|| selected_bridge_z(terrain, &old_cell, ground_z)))
    }

    fn live_structural_bridge(selection: &SelectedSparkCell<'_>) -> Result<bool, SparkWorldError> {
        debug_assert_eq!(selection.role, SparkCellSelectionRole::Cell);
        match &selection.cell {
            CellRef::Dummy { cell } => {
                Ok(cell.snapshot().bridge_flags_0x1180 & BRIDGE_FLAG_STRUCTURAL != 0)
            }
            CellRef::Real(cell) => Ok(cell.bridge_facts.has_structural_bridge()),
        }
    }

    fn building_collision_for_selection(
        &self,
        selection: &SelectedSparkCell<'_>,
    ) -> Result<Option<bool>, SparkWorldError> {
        match &selection.cell {
            CellRef::Dummy { .. } => Ok(None),
            CellRef::Real(cell) => self.building_collision(cell.rx, cell.ry),
        }
    }

    fn wall_overlay_for_selection(
        &self,
        selection: &SelectedSparkCell<'_>,
    ) -> Result<Option<u8>, SparkWorldError> {
        match &selection.cell {
            CellRef::Dummy { .. } => Ok(None),
            CellRef::Real(cell) => {
                let (rx, ry) = (cell.rx, cell.ry);
                let overlay = self.overlays.ok_or(SparkWorldError::MissingOverlayGrid)?;
                if rx >= overlay.width() || ry >= overlay.height() {
                    return Err(SparkWorldError::UnavailableOverlayCell { rx, ry });
                }
                Ok(overlay.cell(rx, ry).overlay_id)
            }
        }
    }

    fn slope_matrix_for_selection(
        &self,
        selection: &SelectedSparkCell<'_>,
    ) -> Result<[NativeF32Bits; 12], SparkWorldError> {
        debug_assert_eq!(selection.role, SparkCellSelectionRole::Slope);
        let slope_type = match &selection.cell {
            CellRef::Real(cell) => cell.slope_type,
            CellRef::Dummy { cell } => cell.snapshot().slope_type,
        };
        slope_matrix(slope_type).ok_or(SparkWorldError::UnsupportedSlope(slope_type))
    }

    fn building_collision(&self, rx: u16, ry: u16) -> Result<Option<bool>, SparkWorldError> {
        let Some(building) = self.first_building(rx, ry)? else {
            return Ok(None);
        };
        if building.laser_fence {
            return Err(SparkWorldError::UnsupportedLaserFence(building.id));
        }
        Ok(Some(!building.strange))
    }

    /// The cell's first Building (`CellClass::GetBuilding @ 0x0047C520`):
    /// its id, `LaserFence=` and its IsStrange answer (vt+0x80: a 1x1 type
    /// that undeploys into a known type).
    fn first_building(&self, rx: u16, ry: u16) -> Result<Option<CellBuilding>, SparkWorldError> {
        let Some(sid) = self
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
        else {
            return Ok(None);
        };
        let entity = self
            .entities
            .get(sid)
            .ok_or(SparkWorldError::MissingOccupantEntity(sid))?;

        // Native stops at the first building in the selected object list.
        let object = self
            .interner
            .object_type(entity.type_ref(), self.rules)
            .ok_or(SparkWorldError::MissingObjectType(entity.stable_id()))?;
        let undeploys_from_one_by_one = object
            .undeploys_into
            .as_deref()
            .and_then(|target| self.rules.object(target))
            .is_some()
            && object.foundation.dimensions() == (1, 1);
        Ok(Some(CellBuilding {
            id: entity.stable_id(),
            laser_fence: object.laser_fence,
            strange: undeploys_from_one_by_one,
        }))
    }
}

struct CellBuilding {
    id: u64,
    laser_fence: bool,
    strange: bool,
}

/// Ares 3.0 UpdateSparkMovement (Ares.dll `10028900`, `1002895E..10028B1B`):
/// whether a spark moving from `old` to `new` dies on the world. Its cell is
/// the one at the new coordinate (the inlined `MapClass::GetCellAt`, dummy
/// when outside). It dies below that cell's floor (`0x0047B3A0`); across the
/// bridge deck (floor + `0x1A0`) when that cell or the old one has a
/// structural bridge; and within 150 leptons above the floor on the cell's
/// first Building, unless an offline laser fence (`LaserFenceFrame >= 8`) or
/// IsStrange, or without one on a wall overlay (`ConnectsToOverlay(-1, -1)`,
/// `0x00480510`, with Ares' own `Wall=` answer at `0x480534`).
///
/// Without resolved terrain (fixtures) a spark meets nothing, the policy of
/// [`constructor_ground_height`].
///
/// RESIDUAL: VERA keeps no LaserFenceFrame (`+0x618`), so a `LaserFence=yes`
/// building counts as an online section. VERA builds no fence sections.
pub(super) fn ares_spark_dies(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    rules: &RuleSet,
    old: IVec3,
    new: IVec3,
) -> Result<bool, SparkWorldError> {
    let Some(terrain) = resolved_terrain else {
        return Ok(false);
    };
    let ground = select_cell(terrain, SparkCellSelectionRole::Ground, new.x, new.y);
    let floor = ground_height_for_selection(&ground, new.x, new.y)?;
    if new.z < floor {
        return Ok(true);
    }
    let cell = select_cell(terrain, SparkCellSelectionRole::Cell, new.x, new.y);
    if let Some(deck) = SparkCollisionWorld::bridge_crossing_plane(terrain, &cell, floor, || {
        select_cell(terrain, SparkCellSelectionRole::Cell, old.x, old.y)
    })? {
        let crossed = if new.z < deck {
            old.z >= deck
        } else {
            old.z < deck
        };
        if crossed {
            return Ok(true);
        }
    }
    if new.z.wrapping_sub(150) >= floor {
        return Ok(false);
    }
    let CellRef::Real(real) = &cell.cell else {
        // The dummy cell holds no Building and overlay -1.
        return Ok(false);
    };
    let world = SparkCollisionWorld {
        occupancy,
        entities,
        interner,
        terrain: resolved_terrain,
        overlays,
        rules,
    };
    if let Some(building) = world.first_building(real.rx, real.ry)? {
        return Ok(!building.strange);
    }
    let overlay = world.wall_overlay_for_selection(&cell)?;
    Ok(matches!(
        crate::sim::cell_kernel::wall_connection_step(
            overlay.map_or(-1, i32::from),
            -1,
            Some(rules.overlay_registry()),
            rules.ares_form(),
        ),
        crate::sim::cell_kernel::WallConnectionStep::Return(true)
    ))
}

#[cfg(all(test, tests_sim_p_s))]
pub(super) mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use glam::IVec3;

    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::occupancy::CellListInsertion;
    use crate::sim::overlay_grid::OverlayGrid;

    pub(in crate::sim::particles) fn terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            tileset_index: None,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        }
    }

    fn motion_at(x: i32, y: i32) -> SparkMotionStep {
        motion_between(IVec3::new(x, y, 100), IVec3::new(x, y, 100))
    }

    fn motion_between(old_coords: IVec3, candidate_coords: IVec3) -> SparkMotionStep {
        SparkMotionStep {
            old_coords,
            candidate_coords,
            candidate_f32: [
                NativeF32Bits::from_bits((candidate_coords.x as f32).to_bits()),
                NativeF32Bits::from_bits((candidate_coords.y as f32).to_bits()),
                NativeF32Bits::from_bits((candidate_coords.z as f32).to_bits()),
            ],
            persistent_velocity: [NativeF32Bits::POSITIVE_ZERO; 3],
            probe_velocity: [NativeF32Bits::POSITIVE_ZERO; 3],
        }
    }

    pub(in crate::sim::particles) fn one_cell_sim(cell: ResolvedTerrainCell) -> Simulation {
        let mut sim = Simulation::new();
        *sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(1, 1, vec![cell]));
        *sim.map.overlay_grid = Some(OverlayGrid::new(1, 1));
        sim
    }

    fn empty_rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str("")).unwrap()
    }

    fn add_building(
        occupancy: &mut OccupancyGrid,
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        id: u64,
        type_name: &str,
    ) {
        let owner = interner.intern("Neutral");
        let type_ref = interner.intern(type_name);
        let entity = GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            EntityCategory::Structure,
            0,
            0,
            false,
        );
        entities.insert(entity);
        occupancy.add(
            0,
            0,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
    }

    #[test]
    fn fixed_stride_lookup_preserves_native_aliasing() {
        let terrain = ResolvedTerrainGrid::from_cells(1, 1, vec![terrain_cell(0, 0)]);
        assert!(matches!(
            select_cell(&terrain, SparkCellSelectionRole::Cell, 512 * 256, -256).cell,
            CellRef::Real(_)
        ));
        assert!(matches!(
            select_cell(&terrain, SparkCellSelectionRole::Cell, -256, 0).cell,
            CellRef::Dummy { .. }
        ));
    }

    #[test]
    fn matrix_table_preserves_exact_aliases_and_identity_tail() {
        assert_eq!(slope_matrix(5), slope_matrix(9));
        assert_eq!(slope_matrix(6), slope_matrix(10));
        assert_eq!(slope_matrix(7), slope_matrix(11));
        assert_eq!(slope_matrix(8), slope_matrix(12));
        for slope in 17..=20 {
            assert_eq!(slope_matrix(slope), slope_matrix(0));
        }
        assert_eq!(slope_matrix(1).unwrap()[0].bits(), 0x3f5f3968);
        assert_eq!(slope_matrix(16).unwrap()[10].bits(), 0x3f5f397a);
        assert_eq!(slope_matrix(21), None);
    }

    #[test]
    fn world_query_uses_fixed_stride_alias_for_real_cell_data() {
        let mut cell = terrain_cell(0, 0);
        cell.level = 2;
        let sim = one_cell_sim(cell);
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy()
            .stamp_coord(77, -9);
        let rules = empty_rules();
        let aliased = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap()
        .query(motion_at(512 * 256, -256))
        .unwrap();
        assert_eq!(aliased.ground_z, 208);
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
                .coord,
            (77, -9),
            "a fixed-stride real alias leaves the dummy untouched"
        );
    }

    #[test]
    fn gsi_04_03_production_selection_seam_records_native_query_transcript() {
        let sim = one_cell_sim(terrain_cell(0, 0));
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(0, 0, 200), IVec3::new(256, 0, 200));
        let mut transcript = Vec::new();

        let facts = world
            .query_with_selector(motion, |role, x, y| {
                transcript.push((role, x, y));
                select_cell(terrain, role, x, y)
            })
            .unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
            ]
        );
        assert!(
            facts.slope_matrix.is_none(),
            "no collision performs no slope lookup"
        );
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (1, 0));
    }

    #[test]
    fn gsi_04_03_collision_reselects_candidate_slope_after_old_cell_lookup() {
        let sim = one_cell_sim(terrain_cell(0, 0));
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(0, 0, 20), IVec3::new(256, 0, -100));
        let mut transcript = Vec::new();

        let facts = world
            .query_with_selector(motion, |role, x, y| {
                transcript.push((role, x, y));
                select_cell(terrain, role, x, y)
            })
            .unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
                (SparkCellSelectionRole::Slope, 256, 0),
            ]
        );
        assert!(facts.slope_matrix.is_some());
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (1, 0));
    }

    #[test]
    fn gsi_04_03_dummy_collision_uses_exact_nonzero_slope_and_candidate_restamp() {
        let sim = one_cell_sim(terrain_cell(0, 0));
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        terrain.test_set_dummy_cell_level_slope(0, 5);
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let motion = motion_between(IVec3::new(512, 0, 20), IVec3::new(320, 192, -100));
        let (facts, transcript) = world.query_with_transcript(motion).unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 320, 192),
                (SparkCellSelectionRole::Cell, 320, 192),
                (SparkCellSelectionRole::Cell, 512, 0),
                (SparkCellSelectionRole::Slope, 320, 192),
            ]
        );
        assert_eq!(facts.slope_matrix, Some(slope_matrix(5).unwrap()));
        assert_eq!(
            terrain.shared_cell_dummy().snapshot().coord,
            (1, 0),
            "the collision-only slope selection must restamp the candidate after old"
        );
    }

    #[test]
    fn gsi_04_03_candidate_and_old_dummy_no_collision_finishes_with_old_stamp() {
        let sim = one_cell_sim(terrain_cell(0, 0));
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(512, 0, 200), IVec3::new(256, 0, 200));
        let mut transcript = Vec::new();

        let facts = world
            .query_with_selector(motion, |role, x, y| {
                transcript.push((role, x, y));
                select_cell(terrain, role, x, y)
            })
            .unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
                (SparkCellSelectionRole::Cell, 512, 0),
            ]
        );
        assert!(facts.slope_matrix.is_none());
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (2, 0));
    }

    #[test]
    fn gsi_04_03_candidate_real_old_dummy_retains_real_candidate_view() {
        let sim = one_cell_sim(terrain_cell(0, 0));
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(256, 0, 200), IVec3::new(0, 0, 200));
        let mut transcript = Vec::new();

        let facts = world
            .query_with_selector(motion, |role, x, y| {
                transcript.push((role, x, y));
                select_cell(terrain, role, x, y)
            })
            .unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 0, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
            ]
        );
        assert_eq!(facts.bridge_z, None);
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (1, 0));
    }

    #[test]
    fn gsi_04_03_candidate_dummy_ignores_old_real_contact_contents() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n1=Solid\n[Solid]\nFoundation=2x2\n",
        ))
        .unwrap();
        let mut sim = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Solid",
        );
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .cell_mut_for_test(0, 0)
            .overlay_id = Some(0x02);
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(0, 0, 100), IVec3::new(256, 0, 100));
        let (facts, transcript) = world.query_with_transcript(motion).unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
            ]
        );
        assert!(!facts.accepted_building);
        assert_eq!(facts.wall_overlay_id, None);
        assert!(facts.slope_matrix.is_none());
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (1, 0));
    }

    #[test]
    fn gsi_04_03_candidate_real_keeps_wall_after_old_dummy_restamp() {
        let mut sim = one_cell_sim(terrain_cell(0, 0));
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .cell_mut_for_test(0, 0)
            .overlay_id = Some(0x02);
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let motion = motion_between(IVec3::new(256, 0, 100), IVec3::new(0, 0, 100));
        let (facts, transcript) = world.query_with_transcript(motion).unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 0, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
                (SparkCellSelectionRole::Slope, 0, 0),
            ]
        );
        assert!(!facts.accepted_building);
        assert_eq!(facts.wall_overlay_id, Some(0x02));
        assert!(facts.slope_matrix.is_some());
        assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (1, 0));
    }

    #[test]
    fn gsi_04_03_dummy_structural_no_crossing_skips_old_and_slope_selection() {
        let mut sim = one_cell_sim(terrain_cell(0, 0));
        *sim.map.overlay_grid = None;
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        terrain
            .shared_cell_dummy()
            .set_bridge_flags_0x1180(BRIDGE_FLAG_STRUCTURAL);
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let motion = motion_between(IVec3::new(0, 0, 0), IVec3::new(256, 0, 300));
        let mut transcript = Vec::new();

        let facts = world
            .query_with_selector(motion, |role, x, y| {
                transcript.push((role, x, y));
                select_cell(terrain, role, x, y)
            })
            .unwrap();

        assert_eq!(
            facts.bridge_z,
            Some(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        );
        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
            ]
        );
        assert!(facts.slope_matrix.is_none());
    }

    #[test]
    fn gsi_04_03_overlay_and_slope_dependencies_are_lazy() {
        let mut sim = one_cell_sim(terrain_cell(0, 0));
        *sim.map.overlay_grid = None;
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();

        let clear = world
            .query(motion_between(IVec3::new(0, 0, 200), IVec3::new(0, 0, 200)))
            .unwrap();
        assert!(clear.slope_matrix.is_none());

        assert_eq!(
            world.query(motion_between(IVec3::new(0, 0, 100), IVec3::new(0, 0, 100),)),
            Err(SparkWorldError::MissingOverlayGrid)
        );
    }

    #[test]
    fn gsi_04_03_building_and_wall_queries_obey_native_lazy_gates() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n1=Solid\n[Solid]\nFoundation=2x2\n",
        ))
        .unwrap();

        let mut corrupt = one_cell_sim(terrain_cell(0, 0));
        corrupt.occupancy_mut().add(
            0,
            0,
            999,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        *corrupt.map.overlay_grid = None;
        let world = SparkCollisionWorld::new(
            &corrupt.substrate.occupancy,
            &corrupt.substrate.entities,
            &corrupt.interner,
            corrupt.map.resolved_terrain.as_ref(),
            corrupt.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        assert!(
            world
                .query(motion_between(IVec3::new(0, 0, 200), IVec3::new(0, 0, 200),))
                .is_ok()
        );
        assert_eq!(
            world.query(motion_between(IVec3::new(0, 0, 100), IVec3::new(0, 0, 100),)),
            Err(SparkWorldError::MissingOccupantEntity(999))
        );

        let mut accepted = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut accepted.substrate.occupancy,
            &mut accepted.substrate.entities,
            &mut accepted.interner,
            1,
            "Solid",
        );
        *accepted.map.overlay_grid = None;
        let facts = SparkCollisionWorld::new(
            &accepted.substrate.occupancy,
            &accepted.substrate.entities,
            &accepted.interner,
            accepted.map.resolved_terrain.as_ref(),
            accepted.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap()
        .query(motion_between(IVec3::new(0, 0, 100), IVec3::new(0, 0, 100)))
        .unwrap();
        assert!(facts.accepted_building);
        assert_eq!(
            facts.wall_overlay_id, None,
            "accepted building suppresses wall read"
        );
        assert!(facts.slope_matrix.is_some());
    }

    #[test]
    fn spark_moving_off_bridge_crosses_the_old_cells_fixed_deck() {
        let mut bridge = terrain_cell(0, 0);
        bridge.level = 7;
        bridge.bridge_facts.raw_flags =
            BRIDGE_FLAG_STRUCTURAL | crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
        let mut terrain = ResolvedTerrainGrid::from_cells(2, 1, vec![bridge, terrain_cell(1, 0)]);
        let anchor = terrain.native_cell_identity((0, 0));
        terrain.set_authored_high_bridge_deck(anchor, 10);
        let mut sim = Simulation::new();
        *sim.map.resolved_terrain = Some(terrain);
        let rules = empty_rules();
        let motion = motion_between(IVec3::new(255, 0, 1050), IVec3::new(256, 0, 1030));
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let collision =
            super::super::spark::resolve_collision(motion, world.query(motion).unwrap()).unwrap();
        assert_eq!(collision.committed_coords.z, 1040);
        assert!(
            ares_spark_dies(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &rules,
                motion.old_coords,
                motion.candidate_coords
            )
            .unwrap()
        );
        assert_eq!(
            smoke_bridge_deck(sim.map.resolved_terrain.as_ref(), motion.old_coords).unwrap(),
            Some(1040)
        );
    }

    #[test]
    fn gsi_04_03_bridge_crossing_skips_contact_dependencies_and_selects_slope() {
        let mut cell = terrain_cell(0, 0);
        cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let mut sim = one_cell_sim(cell);
        sim.occupancy_mut().add(
            0,
            0,
            999,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        *sim.map.overlay_grid = None;
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        let motion = motion_between(IVec3::new(0, 0, 500), IVec3::new(0, 0, 100));
        let (facts, transcript) = world.query_with_transcript(motion).unwrap();

        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 0, 0),
                (SparkCellSelectionRole::Cell, 0, 0),
                (SparkCellSelectionRole::Slope, 0, 0),
            ]
        );
        assert_eq!(
            facts.bridge_z,
            Some(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        );
        assert!(!facts.accepted_building);
        assert_eq!(facts.wall_overlay_id, None);
        assert!(facts.slope_matrix.is_some());
    }

    #[test]
    fn gsi_04_03_null_mask_and_invalid_linear_cells_are_normal_dummy_results() {
        let mut terrain =
            ResolvedTerrainGrid::from_cells(2, 1, vec![terrain_cell(0, 0), terrain_cell(1, 0)]);
        terrain.test_set_native_allocated_cells(&[(0, 0)]);
        let mut sim = Simulation::new();
        *sim.map.resolved_terrain = Some(terrain);
        let rules = empty_rules();
        let world = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();

        for x in [256, -256, i32::MAX] {
            let facts = world
                .query(motion_between(IVec3::new(x, 0, 200), IVec3::new(x, 0, 200)))
                .unwrap();
            assert!(facts.slope_matrix.is_none(), "x={x}");
        }
    }

    #[test]
    fn cell_building_query_excluded_building_suppresses_wall_fallback() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=Vehicle\n[BuildingTypes]\n0=Deployable\n\
             [Deployable]\nUndeploysInto=Vehicle\nFoundation=1x1\n",
        ))
        .unwrap();
        let mut sim = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Deployable",
        );
        // Original62C88A branches on a null Building, not on its later virtual80
        // answer. A nonnull excluded Building must suppress even a wall read.
        *sim.map.overlay_grid = None;
        let facts = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap()
        .query(motion_at(0, 0))
        .expect("excluded building does not query overlay");
        assert!(!facts.accepted_building);
        assert_eq!(facts.wall_overlay_id, None);
        assert!(facts.slope_matrix.is_none());
    }

    #[test]
    fn first_building_exclusion_does_not_scan_later_buildings() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n1=Vehicle\n\
             [BuildingTypes]\n1=Deployable\n2=Solid\n3=Fence\n\
             [Vehicle]\nFixtureOnly=1\n\
             [Deployable]\nUndeploysInto=Vehicle\nFoundation=1x1\n\
             [Solid]\nFoundation=2x2\n\
             [Fence]\nLaserFence=yes\nFoundation=1x1\n",
        ))
        .unwrap();

        let mut ordered = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut ordered.substrate.occupancy,
            &mut ordered.substrate.entities,
            &mut ordered.interner,
            1,
            "Deployable",
        );
        add_building(
            &mut ordered.substrate.occupancy,
            &mut ordered.substrate.entities,
            &mut ordered.interner,
            2,
            "Solid",
        );
        let world = SparkCollisionWorld::new(
            &ordered.substrate.occupancy,
            &ordered.substrate.entities,
            &ordered.interner,
            ordered.map.resolved_terrain.as_ref(),
            ordered.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        assert_eq!(world.building_collision(0, 0), Ok(Some(false)));

        let mut solid = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut solid.substrate.occupancy,
            &mut solid.substrate.entities,
            &mut solid.interner,
            2,
            "Solid",
        );
        let world = SparkCollisionWorld::new(
            &solid.substrate.occupancy,
            &solid.substrate.entities,
            &solid.interner,
            solid.map.resolved_terrain.as_ref(),
            solid.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        assert_eq!(world.building_collision(0, 0), Ok(Some(true)));

        let mut fence = one_cell_sim(terrain_cell(0, 0));
        add_building(
            &mut fence.substrate.occupancy,
            &mut fence.substrate.entities,
            &mut fence.interner,
            3,
            "Fence",
        );
        let world = SparkCollisionWorld::new(
            &fence.substrate.occupancy,
            &fence.substrate.entities,
            &fence.interner,
            fence.map.resolved_terrain.as_ref(),
            fence.map.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap();
        assert_eq!(
            world.building_collision(0, 0),
            Err(SparkWorldError::UnsupportedLaserFence(3))
        );
    }
}
