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

pub struct ResolvedBounceTerrain<'a> {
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
        let slope = match self.select_cell(coord) {
            CellRef::Real(cell) => cell.slope_type,
            CellRef::Dummy { cell } => cell.snapshot().slope_type,
        };
        crate::map::voxel_slope::ramp_row(slope, self.rules.phobos())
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

#[cfg(any(test, feature = "test-support"))]
pub mod test_fixture {
    use super::ResolvedBounceTerrain;
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, test_flat_cell};
    use crate::rules::ruleset::RuleSet;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::world::Simulation;
    use serde_json::Value;

    fn terrain_cell(x: u16, y: u16) -> ResolvedTerrainCell {
        let mut cell = test_flat_cell(x, y);
        cell.bridge_facts.raw_flags = 0;
        cell
    }

    pub fn fixture(case: &Value) -> Simulation {
        let rows = case["cells"].as_array().unwrap();
        let width = rows
            .iter()
            .map(|c| c[0].as_u64().unwrap() as u16 + 1)
            .max()
            .unwrap_or(1);
        let height = rows
            .iter()
            .map(|c| c[1].as_u64().unwrap() as u16 + 1)
            .max()
            .unwrap_or(1);
        let mut cells: Vec<_> = (0..height)
            .flat_map(|y| (0..width).map(move |x| terrain_cell(x, y)))
            .collect();
        let mut allocated = Vec::new();
        let mut overlays = OverlayGrid::new(width, height);
        for row in rows {
            let x = row[0].as_u64().unwrap() as u16;
            let y = row[1].as_u64().unwrap() as u16;
            let mut cell = terrain_cell(x, y);
            cell.level = row[2].as_i64().unwrap() as u8;
            cell.slope_type = row[3].as_u64().unwrap() as u8;
            cell.bridge_facts.raw_flags = row[4].as_u64().unwrap() as u32;
            cell.has_bridge_deck =
                cell.bridge_facts.raw_flags & 256 != 0 || row[5].as_i64() == Some(237);
            let overlay = row[5].as_i64().unwrap();
            overlays.cell_mut_for_test(x, y).overlay_id = (overlay >= 0).then_some(overlay as u16);
            cells[usize::from(y) * usize::from(width) + usize::from(x)] = cell;
            allocated.push((x, y));
        }
        let mut grid = ResolvedTerrainGrid::from_cells(width, height, cells);
        grid.test_set_native_allocated_cells(&allocated);
        grid.test_set_dummy_cell_level_slope(
            case["dummy_level"].as_i64().unwrap() as i8,
            case["dummy_slope"].as_u64().unwrap() as u8,
        );
        grid.shared_cell_dummy()
            .set_bridge_flags_0x1180(case["dummy_flags"].as_u64().unwrap() as u32);
        grid.shared_cell_dummy().stamp_coord(1234, -2345);
        let mut sim = Simulation::new();
        sim.map.resolved_terrain = Some(grid);
        sim.map.overlay_grid = Some(overlays);
        if let Some(objects) = case["objects"].as_array() {
            for kind in objects {
                let name = kind.as_str().unwrap();
                let id = sim.substrate.allocate_stable_id();
                let owner = sim.interner.intern("Neutral");
                let type_ref = sim.interner.intern(name);
                let category = if name == "nonbuilding" {
                    EntityCategory::Unit
                } else {
                    EntityCategory::Structure
                };
                let (entity, hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                    id,
                    0,
                    0,
                    0,
                    0,
                    owner,
                    crate::sim::combat::Health::new(100),
                    type_ref,
                    category,
                    0,
                    0,
                    false,
                );
                sim.substrate.entities.insert_pair((entity, hot));
                sim.occupancy_mut().add(
                    0,
                    0,
                    id,
                    MovementLayer::Ground,
                    None,
                    crate::sim::occupancy::CellListInsertion::from_category(category),
                );
            }
        }
        sim
    }

    pub fn fixture_overlay_types() -> String {
        let name = |index: usize| match index {
            0 => "GASAND".to_owned(),
            2 => "GAWALL".to_owned(),
            26 => "NAWALL".to_owned(),
            237 => "BRIDGEB1".to_owned(),
            243 => "GAFWLL".to_owned(),
            _ => format!("OVERLAY{index}"),
        };
        let mut text = String::from("[OverlayTypes]\n");
        for index in 0..=243 {
            text.push_str(&format!("{index}={}\n", name(index)));
        }
        for wall in ["GASAND", "GAWALL", "NAWALL", "GAFWLL"] {
            text.push_str(&format!("[{wall}]\nWall=yes\n"));
        }
        text
    }

    pub fn fixture_rules() -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "{}[BuildingTypes]\n0=building\n1=undeploy\n2=large_undeploy\n[VehicleTypes]\n0=nonbuilding\n[building]\nName=Building\n[undeploy]\nUndeploysInto=nonbuilding\n[large_undeploy]\nUndeploysInto=nonbuilding\n[nonbuilding]\nSpeed=5\n[VoxelAnims]\n0=TIRE\n[TIRE]\nElasticity=0.8\nMinZVel=28\nMaxZVel=32\nMaxXYVel=10\nDuration=150\n",
                fixture_overlay_types()
            )),
            &crate::rules::ini_parser::IniFile::from_str(
                "[building]\nFoundation=1x1\n[undeploy]\nFoundation=1x1\n[large_undeploy]\nFoundation=2x2\n",
            ),
        )
        .unwrap()
    }

    pub type BounceTerrainView<'a> = ResolvedBounceTerrain<'a>;
}

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bounce_terrain_tests.rs"]
mod tests;
