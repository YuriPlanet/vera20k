//! Current-cell updates for retained native radar terrain layers.
//!
//! This is the GPU-free body used by `MinimapRenderer` after the simulation's
//! terrain-dirty generation changes. Full reconstruction and these updates
//! both consume `CurrentRadarCellAuthority`.

use std::collections::{BTreeSet, HashMap};

use super::current_cell::CurrentRadarCellAuthority;
use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::{MINIMAP_WIDTH, OverlayPixel, TerrainPixels, set_pixel};
use super::projection::aperture_pixel;
use super::terrain::{NativeRadarCellColors, NativeRadarCellUpdate, NativeRadarTerrainSurface};

pub struct RadarTerrainUpdateLayers<'a> {
    /// The mapless fallback's terrain; a generated surface keeps its own.
    pub base_rgba: &'a mut Vec<u8>,
    pub terrain_pixels: &'a TerrainPixels,
    pub overlay_pixels: &'a mut Vec<OverlayPixel>,
    pub native_surface: Option<NativeRadarSurfaceGeometry>,
    pub native_terrain: &'a mut Option<NativeRadarTerrainSurface>,
    /// The live MapClass playfield; `None` for a fixture without one.
    pub playfield: Option<crate::map::playfield::PlayfieldBounds>,
}

/// A retained-radar terrain update staged before final frame composition.
///
/// Retained pixels may already have changed when an upload fails. The retained
/// generation is deliberately committed only by [`Self::finish_with_upload`],
/// so the next presentation visit re-runs the idempotent CellClass projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StagedRadarTerrainUpdate {
    pub(super) repaint_rect: Option<[i32; 4]>,
    observed_generation: u64,
    acknowledge_generation: Option<u64>,
}

impl StagedRadarTerrainUpdate {
    /// Run the presentation-owned upload and commit its retained generation
    /// only after that boundary reports success.
    pub fn finish_with_upload<E>(
        self,
        last_generation: &mut u64,
        upload: impl FnOnce() -> Result<(), E>,
    ) -> Result<Option<u64>, E> {
        upload()?;
        *last_generation = self.observed_generation;
        Ok(self.acknowledge_generation)
    }

    pub fn finish_infallible(
        self,
        last_generation: &mut u64,
        upload: impl FnOnce(),
    ) -> Option<u64> {
        match self.finish_with_upload(last_generation, || {
            upload();
            Ok::<(), std::convert::Infallible>(())
        }) {
            Ok(generation) => generation,
            Err(never) => match never {},
        }
    }
}

/// Radar terrain cells drained from the simulation and not yet uploaded.
///
/// The client moves the simulation's pending batch here every frame
/// (`SimRuntime::take_radar_terrain_dirty`), so the minimap presents and
/// retries from its own state and never writes the simulation. A cell joins
/// once; the generation advances whenever one joins, and only an upload of
/// the current generation clears the backlog, so a failed or skipped upload
/// retries and a stale acknowledgement cannot drop newer cells.
#[derive(Debug, Default)]
pub struct RadarTerrainBacklog {
    cells: Vec<(u16, u16)>,
    index: BTreeSet<(u16, u16)>,
    generation: u64,
}

impl RadarTerrainBacklog {
    pub fn extend(&mut self, cells: impl IntoIterator<Item = (u16, u16)>) {
        let mut changed = false;
        for cell in cells {
            if self.index.insert(cell) {
                self.cells.push(cell);
                changed = true;
            }
        }
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn cells(&self) -> &[(u16, u16)] {
        &self.cells
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Clears the backlog after an upload of `generation` completed. A stale
    /// generation or an empty backlog is refused.
    pub fn acknowledge(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.cells.is_empty() {
            return false;
        }
        self.cells.clear();
        self.index.clear();
        true
    }

    /// Drops cells from an abandoned timeline: a restore rebuilds the radar
    /// from the restored cells, not from a replay of earlier marks.
    pub(super) fn clear(&mut self) {
        self.cells.clear();
        self.index.clear();
    }
}

impl AsMut<RadarTerrainBacklog> for RadarTerrainBacklog {
    fn as_mut(&mut self) -> &mut RadarTerrainBacklog {
        self
    }
}

/// Stage one newly published simulation batch through the retained radar
/// terrain layers. Final upload and acknowledgement are separate ordered
/// commits; see [`StagedRadarTerrainUpdate::finish_with_upload`].
pub fn stage_radar_terrain_dirty_generation(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(crate::rules::overlay_types::OverlayId, u8), [u8; 3]>,
    cells: &[(u16, u16)],
    generation: u64,
    last_generation: u64,
) -> StagedRadarTerrainUpdate {
    if generation == last_generation {
        return StagedRadarTerrainUpdate {
            repaint_rect: None,
            observed_generation: generation,
            acknowledge_generation: None,
        };
    }
    let repaint_rect = apply_radar_terrain_dirty_cells(
        layers,
        authority,
        structural_bridge_color,
        overlay_radar_colors,
        cells,
    );
    StagedRadarTerrainUpdate {
        repaint_rect,
        observed_generation: generation,
        acknowledge_generation: (!cells.is_empty()).then_some(generation),
    }
}

/// Re-run the current CellClass radar source for one acknowledged dirty batch.
///
/// gamemd-derived: `CellClass::GetRadarColor @ 0x0047C060` is called by the
/// terrain-dirty consumer `RadarClass::ClearBackground @ 0x00655250`; its source
/// priority is TerrainClass, current structural-high flag, current overlay,
/// then selected TMP.
pub(super) fn apply_radar_terrain_dirty_cells(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(crate::rules::overlay_types::OverlayId, u8), [u8; 3]>,
    cells: &[(u16, u16)],
) -> Option<[i32; 4]> {
    let Some(surface) = layers.native_terrain.as_mut() else {
        apply_mapless_dirty_cells(
            layers,
            authority,
            structural_bridge_color,
            overlay_radar_colors,
            cells,
        );
        return None;
    };
    // The generated surface bakes overlay precedence into its raw RGB and a
    // changed batch regenerates it for the GPU to compose. The mapless
    // per-cell terrain and overlay layers are not drawn beside it, so they are
    // not maintained; stamping them would leave a non-native pixel when
    // nothing changed.
    let terrain_brightness = surface.terrain_brightness();
    // `ProcessDirtyCells` redraws only a Cell inside the mode-one playfield
    // (`IsCellInPlayfield(cell, 1)`, `0x00655285..0x00655298`); one outside,
    // such as a raised Cell in the top rows, keeps its colour until the
    // radar is rebuilt.
    let playfield = layers.playfield;
    // The batch may read the live world: a raised Cell that projects off the
    // map stamps this query's Dummy, never the simulation's.
    let query = authority
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let in_playfield = |&&(rx, ry): &&(u16, u16)| {
        playfield.is_none_or(|bounds| {
            crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(rx), i32::from(ry)),
                Some(bounds),
                authority.resolved_terrain(),
                query.as_ref(),
            )
        })
    };
    let repaint_rect = terrain_repaint_rect(
        surface.geometry(),
        cells.iter().rev().filter(in_playfield).copied(),
    );
    let changes = cells.iter().filter(in_playfield).filter_map(|&(rx, ry)| {
        let (left, right) = authority.tile_radar_colors(rx, ry, terrain_brightness)?;
        Some(NativeRadarCellUpdate {
            base: NativeRadarCellColors {
                cell: (rx, ry),
                left,
                right,
            },
            override_color: authority
                .source(rx, ry, structural_bridge_color, overlay_radar_colors)
                .map(|(color, _)| color),
        })
    });
    surface.set_cell_states(changes);
    repaint_rect
}

/// 0x00655475..0x00655521 accumulates patches newest first. Moving an
/// exclusive upper bound grows it by one more pixel, even between patches.
fn terrain_repaint_rect(
    geometry: NativeRadarSurfaceGeometry,
    newest_first: impl Iterator<Item = (u16, u16)>,
) -> Option<[i32; 4]> {
    newest_first
        .filter_map(|cell| geometry.terrain_patch_pixels(cell))
        .reduce(|[l, t, r, b], [left, top, right, bottom]| {
            [
                l.min(left),
                t.min(top),
                if right > r { right + 1 } else { r },
                if bottom > b { bottom + 1 } else { b },
            ]
        })
}

/// Mapless fallback (no generated surface): restamp each dirty cell's terrain
/// pixel and update the per-cell overlay list the minimap stamps in list
/// order. A changed cell keeps its first slot, a cleared cell drops every
/// entry, and a new cell appends in batch order. One pass over the list per
/// batch replaces a list scan per dirty cell.
fn apply_mapless_dirty_cells(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(crate::rules::overlay_types::OverlayId, u8), [u8; 3]>,
    cells: &[(u16, u16)],
) {
    let mut updates: Vec<Option<OverlayPixel>> = Vec::new();
    let mut slots: HashMap<(u16, u16), usize> = HashMap::new();
    for &(rx, ry) in cells {
        let Some(terrain_pixel) = layers.terrain_pixels.cell(rx, ry).copied() else {
            continue;
        };
        if let Some((x, y)) =
            aperture_pixel(layers.native_surface, (terrain_pixel.px, terrain_pixel.py))
        {
            set_pixel(layers.base_rgba, MINIMAP_WIDTH, x, y, terrain_pixel.color);
        }
        slots.entry((rx, ry)).or_insert_with(|| {
            let source = authority.source(rx, ry, structural_bridge_color, overlay_radar_colors);
            updates.push(source.map(|(color, classification)| OverlayPixel {
                rx,
                ry,
                px: terrain_pixel.px,
                py: terrain_pixel.py,
                color: [color[0], color[1], color[2], 255],
                classification,
            }));
            updates.len() - 1
        });
    }
    let mut placed = vec![false; updates.len()];
    layers.overlay_pixels.retain_mut(|pixel| {
        let Some(&slot) = slots.get(&(pixel.rx, pixel.ry)) else {
            return true;
        };
        let Some(update) = updates[slot] else {
            return false;
        };
        if !placed[slot] {
            *pixel = update;
            placed[slot] = true;
        }
        true
    });
    layers.overlay_pixels.extend(
        updates
            .into_iter()
            .zip(placed)
            .filter_map(|(update, placed)| update.filter(|_| !placed)),
    );
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn separated_terrain_changes_repaint_the_native_ordered_union() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 100, 140, 108).unwrap();
    // Executed ProcessDirtyCells 655250 through GenerateTerrainSurface 6547C0.
    let a = (55, 49);
    let b = (85, 49);
    for (queue, expected) in [
        (vec![a], [6, 4, 9, 6]),
        (vec![b], [36, 34, 39, 36]),
        (vec![a, b], [6, 4, 39, 36]),
        (vec![b, a], [6, 4, 40, 37]),
    ] {
        assert_eq!(
            terrain_repaint_rect(geometry, queue.into_iter().rev()),
            Some(expected)
        );
    }
}
