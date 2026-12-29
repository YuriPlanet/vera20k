//! Live bridge connections for collapse (56DAE0) and repair (56DB70).
use super::*;
use crate::sim::pathfinding::zone_incremental::{
    PackedZoneCoord, ZoneBatchHost, ZoneRepairKind, recalculate_zone_batch, repair_zone_cell,
    repair_zone_hierarchy_around_cell,
};

impl LivePublication<'_> {
    /// Original586990. The repair/walker owns the ordered input vector; this
    /// callback preserves its duplicates and never rebuilds base connectivity.
    pub(super) fn recalculate_bridge_zones(&mut self, cells: &[CellCoord]) -> Result<(), String> {
        recalculate_zone_batch(self, cells)
    }
    /// The recorded client's update of a bridge cell: Recalc at its own level,
    /// then 56D460 (`removed`) or 56D5A0, and 584550 in both.
    pub(super) fn refresh_damaged_bridge_cell(
        &mut self,
        cell: Cell,
        removed: bool,
    ) -> Result<(), String> {
        let Cell::Real(_) = cell else {
            return Ok(());
        };
        self.recalc_cell(cell, -1)?;
        let (x, y) = self.coord(cell);
        let map = &mut self.sim.map;
        let (Some(zones), Some(path), Some(terrain), Some(bridges)) = (
            map.zone_grid.as_mut(),
            map.path_grid.as_deref(),
            map.resolved_terrain.as_ref(),
            map.bridge_state.as_ref(),
        ) else {
            return Err("bridge has no live navigation".into());
        };
        repair_zone_cell(
            zones,
            PackedZoneCoord::new(x, y),
            if removed {
                ZoneRepairKind::AssignOrphaned
            } else {
                ZoneRepairKind::MergeAdjacent
            },
            path,
            self.sim.playfield_bounds,
            terrain,
            bridges.endpoint_records(),
        );
        Ok(())
    }

    /// MapClass::InvalidateBridgeZones (56DAE0) removes each active record's
    /// links before clearing it. The span requests 56C510 only on a change.
    pub(super) fn invalidate_bridge_zones(&mut self, query: CellCoord) -> Result<(), String> {
        let map = &mut self.sim.map;
        let terrain = map
            .resolved_terrain
            .as_ref()
            .ok_or("bridge has no live terrain")?;
        let bridges = map
            .bridge_state
            .as_mut()
            .ok_or("bridge has no record owner")?;
        let changed = bridges.invalidate_bridge_zones(terrain, query, |record| {
            if let Some(zones) = map.zone_grid.as_mut() {
                zones.remove_bridge_zone_edges(terrain, record);
            }
        });
        self.update_bridge_connectivity(changed)
    }

    /// Keep the route hierarchy and the path cells already published by the
    /// bridge. A 56C510 request also rebuilds base connectivity. Otherwise a
    /// record rescan or changed deck can still affect the bridge redirects.
    pub(super) fn update_bridge_connectivity(&mut self, reset_base: bool) -> Result<(), String> {
        let map = &mut self.sim.map;
        let terrain = map
            .resolved_terrain
            .as_ref()
            .ok_or("bridge has no live terrain")?;
        let bridges = map
            .bridge_state
            .as_ref()
            .ok_or("bridge has no record owner")?;
        if let (Some(path), Some(zones)) = (map.path_grid.as_deref(), map.zone_grid.as_mut())
            && !zones.is_native_load_pending()
            && (path.width(), path.height()) == (terrain.width(), terrain.height())
            && (zones.width(), zones.height()) == (terrain.width(), terrain.height())
        {
            if reset_base {
                zones.rebuild_base_connectivity_preserving_hierarchy(
                    path,
                    terrain,
                    bridges.endpoint_records(),
                );
            } else {
                zones.retain_bridge_records(path, terrain, bridges.endpoint_records());
            }
            return Ok(());
        }
        // A map being initialized can have only one installed navigation view.
        self.sim
            .rebuild_dynamic_navigation(self.rules)
            .then_some(())
            .ok_or_else(|| "could not initialize bridge navigation".into())
    }

    pub(super) fn validate_bridge_zones(&mut self, query: CellCoord) -> Result<bool, String> {
        let sim = &mut self.sim;
        let terrain = sim
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("repair has no live terrain")?;
        let bridges = sim
            .map
            .bridge_state
            .as_mut()
            .ok_or("repair has no bridge record owner")?;
        let zones = sim
            .map
            .zone_grid
            .as_mut()
            .ok_or("repair has no live zone owner")?;
        let path = sim
            .map
            .path_grid
            .as_deref()
            .ok_or("repair has no live path owner")?;
        let bounds = sim.playfield_bounds;
        let result = bridges.validate_repaired_zones(terrain, query, |record| {
            zones.activate_repaired_bridge(terrain, record, bounds)
        });
        // Even a partially completed callback has already changed its active
        // byte. Preserve the same record state in later navigation consumers.
        zones.retain_bridge_records(path, terrain, bridges.endpoint_records());
        result
    }
}

impl ZoneBatchHost for LivePublication<'_> {
    type Error = String;

    fn admitted(&mut self, coord: CellCoord) -> Result<bool, String> {
        let terrain = self
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("zone batch has no live terrain")?;
        Ok(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(coord.0), i32::from(coord.1)),
            self.sim.playfield_bounds,
            Some(terrain),
        ))
    }

    fn clear_fine_zone(&mut self, coord: CellCoord) -> Result<(), String> {
        let zones = self
            .sim
            .map
            .zone_grid
            .as_mut()
            .ok_or("zone batch has no live zone owner")?;
        let (base, hierarchy) = zones.base_and_hierarchy_mut();
        hierarchy.levels_mut()[0]
            .set_native_zone_at(coord, base.native_bridge_source_size(), 0)
            .ok_or_else(|| "zone batch coordinate has no native zone storage".into())
    }

    fn recalc_at(&mut self, coord: CellCoord) -> Result<(), String> {
        // Query and lookup are distinct native operations; both stamp a missing
        // Cell's dummy coordinate before the immediate47D2B0 dummy guard.
        let cell = self.lookup(coord);
        self.recalc_cell(cell, -1)
    }

    fn fine_zone(
        &self,
        coord: CellCoord,
    ) -> Result<crate::sim::pathfinding::zone_map::ZoneId, String> {
        self.sim
            .map
            .zone_grid
            .as_ref()
            .and_then(|zones| zones.hierarchy_zone_at_native(0, (coord.0 as u16, coord.1 as u16)))
            .ok_or_else(|| "zone batch has no native fine-zone storage".into())
    }

    fn patch_hierarchy(&mut self, coord: CellCoord) -> Result<(), String> {
        let sim = &mut self.sim;
        let terrain = sim
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("zone batch has no live terrain")?;
        let bridges = sim
            .map
            .bridge_state
            .as_ref()
            .ok_or("zone batch has no bridge record owner")?;
        let zones = sim
            .map
            .zone_grid
            .as_mut()
            .ok_or("zone batch has no live zone owner")?;
        repair_zone_hierarchy_around_cell(
            zones,
            coord,
            sim.playfield_bounds,
            terrain,
            bridges.endpoint_records(),
        );
        Ok(())
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    include!("bridge_batch_native_tests.rs");
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};
    use std::sync::Arc;

    fn edge_state(
        zone_grid: Option<&ZoneGrid>,
    ) -> Vec<Vec<Vec<(crate::sim::pathfinding::zone_map::ZoneId, u8)>>> {
        let hierarchy = zone_grid
            .unwrap()
            .hierarchy_for(MovementZone::Normal)
            .unwrap();
        (0..3)
            .map(|level| {
                let graph = hierarchy.level(level).unwrap();
                (0..graph.record_slot_count())
                    .map(|zone| {
                        graph
                            .edges(zone as crate::sim::pathfinding::zone_map::ZoneId)
                            .iter()
                            .map(|edge| (edge.neighbor, edge.flag))
                            .collect()
                    })
                    .collect()
            })
            .collect()
    }

    fn broken_span() -> (Simulation, PathGrid) {
        let mut terrain = ResolvedTerrainGrid::from_cells(
            16,
            16,
            (0..16)
                .flat_map(|y| {
                    (0..16).map(move |x| {
                        crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
        for (x, y) in [(5, 5), (10, 5)] {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
        let bridges =
            BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 1, (8, 8));
        // A bridge loaded already broken keeps its native kind0 record inactive.
        assert_eq!(bridges.endpoint_records().len(), 1);
        assert!(!bridges.endpoint_records()[0].active);
        let mut path = PathGrid::from_resolved_terrain(&terrain);
        path.set_blocked(7, 7, true); // Retained structure blocking.
        let mut sim = Simulation::with_seed(31);
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            terrain,
        );
        sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 8,
            off_fc: 0,
            off_100: 0,
            off_104: 8,
            off_108: 8,
        });
        sim.map.zone_grid = Some(
            ZoneGrid::build_with_native_bridge_geometry(
                &path,
                sim.map.resolved_terrain.as_ref().unwrap(),
                bridges.endpoint_records(),
                16,
                16,
                Some((8, 8)),
            )
            .into(),
        );
        sim.map.bridge_state = Some(bridges);
        sim.map.path_grid = Some(Arc::new(path.clone()));
        (sim, path)
    }

    #[test]
    fn live_bridge_validation_recomputes_missing_records_and_survives_cache_reuse() {
        let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        let (mut sim, path) = broken_span();
        sim.map
            .bridge_state
            .as_mut()
            .unwrap()
            .test_set_endpoint_records(Vec::new());
        let before = edge_state(sim.map.zone_grid.as_ref());
        let mut host = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        assert!(!host.validate_bridge_zones((5, 5)).unwrap());
        assert!(sim.map.bridge_state.as_ref().unwrap().endpoint_records()[0].active);
        let after = edge_state(sim.map.zone_grid.as_ref());
        let count = |state: &Vec<Vec<Vec<(crate::sim::pathfinding::zone_map::ZoneId, u8)>>>| {
            state.iter().flatten().map(Vec::len).sum::<usize>()
        };
        assert_eq!(count(&after), count(&before) + 18);
        let mut host = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        assert!(!host.validate_bridge_zones((5, 5)).unwrap());
        assert_eq!(edge_state(sim.map.zone_grid.as_ref()), after);
        crate::sim::world::sim_navigation_rebuild::rebuild_zone_grid(
            sim.playfield_bounds(),
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            sim.map.bridge_state.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &path,
        );
        assert_eq!(
            edge_state(sim.map.zone_grid.as_ref()),
            after,
            "navigation reuse erased native repair edge history"
        );
        assert_eq!(sim.path_grid().unwrap().cell(7, 7), path.cell(7, 7));
        let mut host = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        host.update_bridge_connectivity(true).unwrap();
        assert_eq!(
            edge_state(sim.map.zone_grid.as_ref()),
            after,
            "base connectivity replaced repair hierarchy edges"
        );
        assert_eq!(sim.path_grid().unwrap().cell(7, 7), path.cell(7, 7));
    }

    #[test]
    fn collapsing_a_repaired_span_keeps_the_order_of_surviving_routes() {
        use crate::sim::pathfinding::zone_hierarchy::{
            ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph,
        };

        let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        let (mut sim, path) = broken_span();
        let mut cells = vec![0; 16 * 16];
        for (y, left, right) in [(5, 1, 2), (4, 3, 4), (6, 5, 5)] {
            cells[y * 16 + 5] = left;
            cells[y * 16 + 10] = right;
        }
        let mut graph = ZoneLevelGraph::new(6).with_cell_zone_ids(cells, 16, 16);
        // Existing ordinary connections precede the repair's six flag-zero
        // edges. The southern lane enters the same zone from either end.
        for (from, to) in [(1, 2), (1, 6), (3, 4), (5, 5), (5, 6)] {
            graph.push_edge(from, ZoneEdgeRecord::new(to, 1));
        }
        sim.map
            .zone_grid
            .as_mut()
            .unwrap()
            .set_hierarchy(ZoneHierarchy::new(graph.clone(), graph.clone(), graph));
        let mut host = LivePublication {
            frame_effects: FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        host.validate_bridge_zones((5, 5)).unwrap();
        // 56DB3B calls 584E50. Its search at 5892D0 removes the first
        // destination match, irrespective of the connection's flag.
        host.zones((5, 5));
        assert!(
            !host
                .sim
                .map
                .bridge_state
                .as_ref()
                .unwrap()
                .endpoint_records()[0]
                .active
        );
        host.sim.rebuild_zone_grid(&path);
        for level in edge_state(host.sim.map.zone_grid.as_ref()) {
            assert_eq!(level[1], [(6, 1), (2, 0)]);
            assert!(level[2].is_empty());
            assert_eq!(level[3], [(4, 0)]);
            assert!(level[4].is_empty());
            assert_eq!(level[5], [(6, 1), (5, 0)]);
        }
    }
    #[test]
    fn collapse_clears_the_record_with_a_represented_high_zone_id() {
        use crate::sim::pathfinding::zone_hierarchy::{
            ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph,
        };

        let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        let (mut sim, _) = broken_span();
        let mut host = LivePublication {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: FrameEffects::default(),
        };
        host.validate_bridge_zones((5, 5)).unwrap();
        // An exact continuation can retain an allocated zone past 32767 on
        // a classic-size map. Its index is representable in VERA.
        let mut cells = vec![0; 16 * 16];
        cells[5 * 16 + 5] = 1;
        cells[5 * 16 + 10] = 0x8000;
        let mut fine = ZoneLevelGraph::new(0x8000).with_cell_zone_ids(cells, 16, 16);
        fine.push_edge(1, ZoneEdgeRecord::new(0x8000, 0));
        fine.push_edge(0x8000, ZoneEdgeRecord::new(1, 0));
        let empty = ZoneLevelGraph::new(0).with_cell_zone_ids(vec![0; 16 * 16], 16, 16);
        host.sim
            .map
            .zone_grid
            .as_mut()
            .unwrap()
            .set_hierarchy(ZoneHierarchy::new(fine, empty.clone(), empty));
        host.zones((5, 5));
        assert!(
            !host
                .sim
                .map
                .bridge_state
                .as_ref()
                .unwrap()
                .endpoint_records()[0]
                .active
        );
        let fine = host
            .sim
            .map
            .zone_grid
            .as_ref()
            .unwrap()
            .hierarchy_for(MovementZone::Normal)
            .unwrap()
            .level(0)
            .unwrap();
        assert!(fine.edges(1).is_empty() && fine.edges(0x8000).is_empty());
    }
}
