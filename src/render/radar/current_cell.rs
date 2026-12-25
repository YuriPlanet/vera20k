//! Current CellClass facts consumed by retained radar terrain reconstruction.
//!
//! This adapter keeps full surface rebuilds and incremental dirty-cell updates
//! on one presentation-owned read contract. It never owns or serializes map
//! state; successful save load supplies the restored simulation components.

use std::collections::{BTreeMap, HashMap};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::vision::ObjectSight;

use super::helpers::{
    OverlayClassification, current_cell_radar_source, minimap_overlay_datum,
    radar_colors_for_tmp_metadata,
};
use super::terrain_updates::RadarTerrainBacklog;

/// Only crates and owned walls can change the minimap terrain as sight moves.
/// The value is true while the terrain underneath replaces the overlay.
#[derive(Default)]
pub(super) struct OverlayFog {
    tracked: Option<BTreeMap<(u16, u16), bool>>,
}

impl OverlayFog {
    /// New crates can have a sprite update without a terrain mark. Before
    /// the first view the full surface seed already includes those cells.
    pub(super) fn queue_new_overlays(
        &self,
        entries: &[crate::map::overlay::OverlayEntry],
        rules: &RuleSet,
        backlog: &mut RadarTerrainBacklog,
    ) {
        if self.tracked.is_some() {
            let registry = rules.overlay_registry();
            backlog.extend(entries.iter().filter_map(|entry| {
                let flags = registry.flags(entry.overlay_id)?;
                (flags.crate_type || flags.wall).then_some((entry.rx, entry.ry))
            }));
        }
    }
}

/// Read-only live CellClass authority for one retained-radar reconstruction.
///
/// An outer `Option` at the projection call distinguishes the explicit
/// no-runtime map/presentation fallback from an installed simulation authority. Missing
/// components inside an installed authority fail absent instead of reviving
/// stale presentation entries.
#[derive(Clone, Copy)]
pub struct CurrentRadarCellAuthority<'a> {
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    overlay_grid: Option<&'a OverlayGrid>,
    rules: Option<&'a RuleSet>,
    overlay_fog: Option<&'a BTreeMap<(u16, u16), bool>>,
}

impl<'a> CurrentRadarCellAuthority<'a> {
    pub fn new(
        resolved_terrain: Option<&'a ResolvedTerrainGrid>,
        overlay_grid: Option<&'a OverlayGrid>,
        rules: Option<&'a RuleSet>,
    ) -> Self {
        Self {
            resolved_terrain,
            overlay_grid,
            rules,
            overlay_fog: None,
        }
    }

    /// A rebuilt surface contains every overlay. Seed once, then visit only
    /// tracked cells and new terrain marks. Repaint through the ordinary
    /// client backlog so neither view changes nor scouting modify map state.
    pub(super) fn with_overlay_fog(
        mut self,
        sight: Option<ObjectSight<'_>>,
        history: &'a mut OverlayFog,
        backlog: &mut RadarTerrainBacklog,
    ) -> Self {
        let sight = sight.filter(|s| s.is_match_view());
        let (Some(sight), Some(grid), Some(rules)) = (sight, self.overlay_grid, self.rules) else {
            if let Some(cells) = history.tracked.take() {
                backlog.extend(
                    cells
                        .into_iter()
                        .filter_map(|(cell, hidden)| hidden.then_some(cell)),
                );
            }
            return self;
        };
        let registry = rules.overlay_registry();
        let candidate = |cell: &crate::sim::overlay_grid::OverlayCell| {
            let flags = registry.flags(cell.overlay_id?)?;
            (flags.crate_type || (flags.wall && cell.wall_owner.is_some())).then_some(flags)
        };
        let cells = history.tracked.get_or_insert_with(|| {
            let mut cells = BTreeMap::new();
            if grid.has_any_wall_or_crate(registry) {
                for (x, y, cell) in grid.iter_occupied() {
                    if candidate(cell).is_some() {
                        cells.insert((x, y), false);
                    }
                }
            }
            cells
        });
        for &(x, y) in backlog.cells() {
            if candidate(grid.cell(x, y)).is_some() {
                cells.entry((x, y)).or_default();
            }
        }
        cells.retain(|&(x, y), hidden| {
            let cell = grid.cell(x, y);
            let Some(flags) = candidate(cell) else {
                // Picking up a crate can erase its sprite without a terrain mark.
                backlog.extend([(x, y)]);
                return false;
            };
            let now_hidden = !sight.shows_wall_or_crate(
                (x, y),
                flags.crate_type,
                cell.wall_owner,
                true,
                self.resolved_terrain,
            );
            if *hidden != now_hidden {
                *hidden = now_hidden;
                backlog.extend([(x, y)]);
            }
            true
        });
        self.overlay_fog = Some(cells);
        self
    }

    pub fn resolved_terrain(&self) -> Option<&'a ResolvedTerrainGrid> {
        self.resolved_terrain
    }

    /// Current tile branch of `CellClass::GetRadarColor @ 0x0047C060`.
    /// Bit 0x2000 selects the first sibling TMP only when the pristine
    /// subimage advertised damaged data and the sibling entered the native
    /// variant chain. Both metadata triples remain retained even though this
    /// active function reads RadarLeft and duplicates it into the raw pair.
    pub fn tile_radar_colors(
        self,
        rx: u16,
        ry: u16,
        terrain_brightness: f32,
    ) -> Option<([u8; 3], [u8; 3])> {
        let metadata = self.resolved_terrain?.current_tile_radar_metadata(rx, ry)?;
        Some(radar_colors_for_tmp_metadata(
            metadata.left,
            metadata.right,
            metadata.valid,
            terrain_brightness,
        ))
    }

    /// Resolve the current source branch for `CellClass::GetRadarColor`.
    ///
    /// Verified active YR sources: `CellClass::GetRadarColor @ 0x0047C060`
    /// reads current terrain occupation, structural bridge state, and current
    /// overlay identity/data. Successful load rebuilds the whole authority via
    /// `FUN_00685120 -> RadarClass::Init @ 0x00655B20` after swizzling current
    /// CellClass state; no saved radar pixels or dirty queue participate.
    pub(super) fn source(
        self,
        rx: u16,
        ry: u16,
        structural_bridge_color: [u8; 3],
        overlay_radar_colors: &HashMap<(crate::rules::overlay_types::OverlayId, u8), [u8; 3]>,
    ) -> Option<([u8; 3], OverlayClassification)> {
        let resolved_cell = self
            .resolved_terrain
            .and_then(|terrain| terrain.draw_attributes(rx, ry));
        let terrain_object_present =
            resolved_cell.is_some_and(|cell| cell.terrain_object_occupation.is_some());
        let terrain_object_color = resolved_cell
            .and_then(|cell| cell.terrain_object_minimap_color)
            .unwrap_or([200, 200, 160]);
        // `CellClass+0x140 & 0x100` is the live structural-color branch in
        // `CellClass::GetRadarColor @ 0x0047C060`. Keep it independent from
        // the immutable high-family routing fact: a saved collapse clears the
        // structural bit, but its current Cell+0x44 byte is still the runtime
        // high-bridge overlay authority.
        let structural_bridge_present =
            resolved_cell.is_some_and(|cell| cell.bridge_facts.has_structural_bridge());
        // The high-family slots 47E040 stamps structural, or marks destroyed
        // (0x400) when it clears the deck, read their Cell+0x44 identity with
        // data 0; a family-only auxiliary stamp such as ExtraDir6 keeps
        // neither bit and reads the identity with its data.
        let high_walker = resolved_cell.is_some_and(|cell| {
            cell.bridge_facts.family != crate::map::bridge_facts::BridgeStampFamily::None
                && cell.bridge_facts.raw_flags
                    & (crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                        | crate::map::bridge_facts::BRIDGE_FLAG_DESTROYED_OR_RAMP)
                    != 0
        });
        // Constructor5FC380 stamps structural side cells with Cell+44=-1
        // (native -1 is Rust None); bridge_constructor.json cases8..11 retain
        // these original outputs. GetRadarColor47C060's bit100 branch precedes
        // its overlay branch and cannot be vetoed by absent sprite data or
        // runtime damage state.
        let overlay = self.overlay_grid.and_then(|grid| {
            if self
                .overlay_fog
                .is_some_and(|cells| cells.get(&(rx, ry)) == Some(&true))
            {
                return None;
            }
            let cell = grid.cell(rx, ry);
            let data = if high_walker { 0 } else { cell.overlay_data };
            cell.overlay_id.map(|overlay_id| {
                minimap_overlay_datum(
                    rx,
                    ry,
                    overlay_id,
                    data,
                    self.rules.map(RuleSet::overlay_registry),
                    self.rules,
                )
            })
        });
        current_cell_radar_source(
            terrain_object_present,
            terrain_object_color,
            structural_bridge_present,
            overlay,
            structural_bridge_color,
            overlay_radar_colors,
        )
    }
}

#[cfg(all(test, tests_render_a_r))]
#[path = "current_cell_tests.rs"]
mod tests;

#[cfg(all(test, tests_render_a_r))]
#[path = "current_cell_damage_pipeline_tests.rs"]
mod damage_pipeline_tests;
