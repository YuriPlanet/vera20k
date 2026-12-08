//! Live Cell selection for Bounce439B00/439A10 and VoxelAnim749F30.
//! Evidence: docs/research/PHASE3_BOUNCE_GROUND_QUERY_DELIVERY_NATIVE_REPORT.md.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::bounce::BounceTerrain;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback_leptons};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(all(test, tests_sim_world_a_b))]
use crate::sim::world::Simulation;
use glam::IVec3;

pub(super) struct ResolvedBounceTerrain<'a> {
    pub occupancy: &'a OccupancyGrid,
    pub entities: &'a EntityStore,
    pub interner: &'a StringInterner,
    pub terrain: Option<&'a ResolvedTerrainGrid>,
    pub overlays: Option<&'a OverlayGrid>,
    pub rules: &'a RuleSet,
}

impl<'a> BounceTerrain for ResolvedBounceTerrain<'a> {
    type Cell = CellRef<'a>;

    fn select_cell(&self, coord: IVec3) -> Self::Cell {
        get_cellclass_fallback_leptons(self.terrain, coord.x, coord.y)
    }

    fn ground_height_leptons(&self, coord: IVec3) -> i32 {
        // 578080 selects independently of the subsequent565730 pointer.
        let (level, slope) = match self.select_cell(coord) {
            CellRef::Real(cell) => (cell.level, cell.slope_type),
            CellRef::Dummy { cell } => {
                let snapshot = cell.snapshot();
                (snapshot.level as u8, snapshot.slope_type)
            }
        };
        crate::util::lepton::ground_height_leptons(level, slope, coord.x, coord.y).unwrap_or_else(
            |_| {
                log::warn!("Bounce ground slope {slope} outside native comparison domain");
                0
            },
        )
    }

    fn selected_is_bridge(&self, cell: &Self::Cell) -> bool {
        // 439C23/439A6F test raw CellClass Flags100, not low-bridge identity.
        cell.bridge_flags_0x1180() & 0x100 != 0
    }

    fn selected_fixed_deck_z(&self, selected: &Self::Cell) -> Option<i32> {
        let CellRef::Real(cell) = selected else {
            return None;
        };
        let terrain = self.terrain?;
        let idx = terrain.native_fixed_cell_index(cell.rx as i16, cell.ry as i16)?;
        let identity = crate::map::cell_index::NativeCellIdentity::Real(idx);
        crate::sim::movement::ground_pose::corrected_deck_z(terrain, identity)
    }

    fn cell_height_level(&self, coord: IVec3) -> i32 {
        match self.select_cell(coord) {
            CellRef::Real(cell) => i32::from(cell.level as i8),
            CellRef::Dummy { cell } => i32::from(cell.snapshot().level),
        }
    }

    fn ramp(&self, coord: IVec3) -> u8 {
        // 6D6AD0 performs its own565730 lookup before reading slope11C.
        match self.select_cell(coord) {
            CellRef::Real(cell) => cell.slope_type,
            CellRef::Dummy { cell } => cell.snapshot().slope_type,
        }
    }

    fn cliff_face_direction(&self, coord: IVec3, previous: IVec3) -> Option<u8> {
        let terrain = self.terrain?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        // Bounce439FF1 selects the post-snap receiver independently, then
        // Cell4848B0 reselects the previous world coordinate internally.
        let receiver = cells.lookup_world(coord.x, coord.y);
        crate::sim::cell_kernel::cliff_face_direction(&cells, receiver, (previous.x, previous.y))
    }

    fn has_bounce_surface(&self, selected: &Self::Cell) -> bool {
        // 439CAB retains the initial NEW Cell pointer across the optional OLD
        // lookup. Dummy has no native object list; its overlay identity persists.
        let cell = match selected {
            CellRef::Dummy { cell } => {
                return matches!(
                    crate::sim::cell_kernel::wall_connection_step(
                        cell.overlay_identity_state().0,
                        -1,
                        Some(self.rules.overlay_registry()),
                        self.rules.ares_form(),
                        self.rules
                            .npatch()
                            .then_some(&self.rules.general.building_types),
                    ),
                    crate::sim::cell_kernel::WallConnectionStep::Return(true)
                );
            }
            CellRef::Real(cell) => cell,
        };
        if let Some(sid) =
            self.occupancy
                .first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
        {
            // 439CAD selects a Building before its virtual80 exclusion. A
            // nonnull excluded Building suppresses the wall query as well.
            return self
                .entities
                .get(sid)
                .and_then(|entity| self.interner.object_type(entity.type_ref(), self.rules))
                .is_some_and(|kind| !kind.is_1x1_with_undeploy());
        }
        // 480510(-1,-1) accepts these three raw overlay IDs only (any
        // `Wall=yes` overlay under Ares, hook 0x480534).
        self.overlays
            .filter(|grid| cell.rx < grid.width() && cell.ry < grid.height())
            .is_some_and(|grid| {
                matches!(
                    crate::sim::cell_kernel::wall_connection_step(
                        grid.cell(cell.rx, cell.ry).overlay_id.map_or(-1, i32::from),
                        -1,
                        Some(self.rules.overlay_registry()),
                        self.rules.ares_form(),
                        self.rules
                            .npatch()
                            .then_some(&self.rules.general.building_types),
                    ),
                    crate::sim::cell_kernel::WallConnectionStep::Return(true)
                )
            })
    }

    fn is_water(&self, coord: IVec3) -> bool {
        match self.select_cell(coord) {
            CellRef::Real(cell) => {
                cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
            }
            // Constructor dummy land is Clear; no modelled live writer changes it.
            CellRef::Dummy { .. } => false,
        }
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bounce_terrain_tests.rs"]
mod tests;
