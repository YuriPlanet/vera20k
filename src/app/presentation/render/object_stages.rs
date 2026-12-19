//! Overlap-ordered stages for one retained Display layer replay.
//!
//! VERA scheduling only; no native counterpart. gamemd blits each Display
//! parent in order into one software surface, where switching blitters is
//! free. Here an ordinary GPU draw, a packed composite, a destination edit, a
//! combat light and a surface-line range each need their own render passes,
//! so replaying them strictly in parent order closes and reopens passes
//! around every Anim body, shadow, light and Spark.
//!
//! Draws whose pixel footprints are disjoint commute exactly: each pipeline
//! reads and writes colour and Z only inside its footprint (the packed read
//! halo, a light's copied scratch and a line range's gate and source reads
//! included). So every draw goes to the earliest stage after every earlier
//! draw it overlaps. Same-kind draws that already compose in sequence inside
//! one transaction (ordinary draws in one render pass, read-only edits in one
//! interval, read-write edits in one interval, combat lights in one replayed
//! pass) may share a stage even when they overlap; their order inside
//! the stage stays parent order. Where the adapter has the live depth interval,
//! destination edits and opaque Z-tested bodies compose too, so a row of
//! buildings with shadows falling on each other costs one interval instead of
//! a stage per link (`TerrainDrawRenderer::draw_interval_tail`).
//! Stages replay in index order.
//! Footprints are tested on a tile grid: a false overlap only costs a stage.

const TILE: u32 = 8;

/// Which transaction family replays a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StageKind {
    /// One ordinary render pass; draws compose in submission order.
    Ordinary,
    /// An ordinary draw that a [`Self::DepthTested`] interval can also hold:
    /// an opaque Z-tested SHP body. Alone it replays as [`Self::Ordinary`].
    OpaqueBody,
    /// One packed wave: pairwise disjoint (including a warp's read halo), of
    /// any selectors and Z policies.
    Packed,
    /// Non-warping, non-Z-writing translucent SHP draws; overlapping ones
    /// compose in parent order inside shared windowed replay waves.
    TranslucentShp,
    /// One read-only interval; overlapping edits keep their order inside it.
    EditReadOnly,
    /// One read-write interval; overlapping edits keep their order inside it
    /// (waves, replays or the live depth test, `TerrainDrawRenderer::draw_span`).
    EditReadWrite,
    /// One interval against the live depth test: destination edits of either
    /// Z policy and opaque bodies, in parent order. Edits of one policy alone
    /// keep their own scheduling (`TerrainDrawRenderer::draw_span_tail`).
    /// Never planned on WebGL2, which has no such interval.
    DepthTested,
    /// Combat lights; overlapping ones edit in order within each pass.
    Light,
    /// Surface-line ranges sharing each snapshot/blend pair, pairwise disjoint.
    Lines,
}

impl StageKind {
    /// Whether `next` may share a stage with an earlier draw it overlaps.
    fn composes_in_order(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::Ordinary | Self::OpaqueBody,
                Self::Ordinary | Self::OpaqueBody
            ) | (
                Self::OpaqueBody | Self::DepthTested,
                Self::OpaqueBody | Self::DepthTested
            ) | (Self::TranslucentShp, Self::TranslucentShp)
                | (Self::EditReadOnly, Self::EditReadOnly)
                | (Self::EditReadWrite, Self::EditReadWrite)
                | (Self::Light, Self::Light)
        )
    }

    fn joins(self, next: Self) -> bool {
        self == next || self.composes_in_order(next)
    }

    /// The kind of a stage of this kind once a `next` draw has joined it: an
    /// opaque body takes on what it shares a stage with.
    fn joined(self, next: Self) -> Self {
        if self == Self::OpaqueBody { next } else { self }
    }
}

/// Stages of one replay segment. A barrier command ends a segment: the caller
/// replays [`Self::take`] and starts again from an empty plan.
pub(super) struct ObjectStages<'g, T> {
    columns: u32,
    rows: u32,
    storage: &'g mut crate::render::terrain_draw::StageTileGrid,
    grid_len: usize,
    stages: Vec<(StageKind, Vec<T>)>,
}

impl<'g, T> ObjectStages<'g, T> {
    pub(super) fn with_grid(
        storage: &'g mut crate::render::terrain_draw::StageTileGrid,
        size: [u32; 2],
    ) -> Self {
        let (columns, rows, grid) = storage.prepare(size, TILE);
        let grid_len = grid.len();
        Self {
            columns,
            rows,
            storage,
            grid_len,
            stages: Vec::new(),
        }
    }

    /// Place one draw whose colour/Z reads and writes stay inside `rect`
    /// (`[x, y, width, height]` in attachment pixels, non-empty).
    pub(super) fn push(&mut self, kind: StageKind, rect: [u32; 4], item: T) {
        let [x0, y0, x1, y1] = self.tiles(rect);
        let cols = self.columns as usize;
        let x0 = x0 as usize;
        let x1 = x1 as usize;
        let y0 = y0 as usize;
        let y1 = y1 as usize;
        // Every cell value `above` gives `after` in `{above - 1, above}`, so
        // `max(after)` depends solely on `max_cell = max(above)`. Scanning for
        // `max_cell` without indirect `stages` lookups auto-vectorizes cleanly.
        let (_, _, grid) = self.storage.prepare_raw();
        debug_assert_eq!(grid.len(), self.grid_len);
        let mut max_cell = 0u16;
        for ty in y0..=y1 {
            let row = ty * cols;
            for &cell in &grid[row + x0..=row + x1] {
                max_cell = max_cell.max(cell);
            }
        }
        let first = if max_cell == 0 {
            0
        } else if max_cell == u16::MAX {
            self.stages.len()
        } else {
            let s = max_cell as usize - 1;
            if self.stages[s].0.composes_in_order(kind) {
                s
            } else {
                s + 1
            }
        };
        let stage = match (first..self.stages.len()).find(|&s| self.stages[s].0.joins(kind)) {
            Some(stage) => stage,
            None => {
                self.stages.push((kind, Vec::new()));
                self.stages.len() - 1
            }
        };
        self.stages[stage].0 = self.stages[stage].0.joined(kind);
        self.stages[stage].1.push(item);
        let mark = (stage + 1).min(u16::MAX as usize) as u16;
        for ty in y0..=y1 {
            let row = ty * cols;
            for cell in &mut grid[row + x0..=row + x1] {
                *cell = (*cell).max(mark);
            }
        }
        self.storage.mark_dirty_rows(y0, y1);
    }

    /// The planned stages in replay order; the plan is empty afterwards.
    pub(super) fn take(&mut self) -> Vec<(StageKind, Vec<T>)> {
        self.storage.clear_dirty();
        std::mem::take(&mut self.stages)
    }

    fn tiles(&self, [x, y, width, height]: [u32; 4]) -> [u32; 4] {
        #[cfg(test)]
        if SERIAL.get() {
            return [0, 0, self.columns - 1, self.rows - 1];
        }
        let last = |start: u32, extent: u32| start.saturating_add(extent.max(1) - 1);
        [
            (x / TILE).min(self.columns - 1),
            (y / TILE).min(self.rows - 1),
            (last(x, width) / TILE).min(self.columns - 1),
            (last(y, height) / TILE).min(self.rows - 1),
        ]
    }
}

impl<T> Drop for ObjectStages<'_, T> {
    fn drop(&mut self) {
        self.storage.clear_dirty();
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: every footprint covers the whole surface, so the replay
    /// keeps strict parent order. The reference for pixel-equality tests.
    pub(super) static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    fn stage_items(plan: &mut ObjectStages<'_, u32>) -> Vec<(StageKind, Vec<u32>)> {
        plan.take()
    }

    #[test]
    fn disjoint_anims_share_stages_and_overlaps_keep_parent_order() {
        let packed = StageKind::Packed;
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [256, 64]);
        // Building, its translucent Anim on top, its shadow; then a second
        // building group far to the right; then a sprite clear of both groups
        // and one over the first Anim.
        plan.push(StageKind::Ordinary, [0, 0, 40, 40], 0);
        plan.push(packed, [10, 10, 20, 20], 1);
        plan.push(StageKind::EditReadOnly, [12, 12, 20, 20], 2);
        plan.push(StageKind::Ordinary, [128, 0, 40, 40], 3);
        plan.push(packed, [138, 10, 20, 20], 4);
        plan.push(StageKind::EditReadOnly, [140, 12, 20, 20], 5);
        plan.push(StageKind::Ordinary, [64, 40, 16, 16], 6);
        plan.push(StageKind::Ordinary, [15, 15, 4, 4], 7);
        assert_eq!(
            stage_items(&mut plan),
            [
                (StageKind::Ordinary, vec![0, 3, 6]),
                (packed, vec![1, 4]),
                (StageKind::EditReadOnly, vec![2, 5]),
                (StageKind::Ordinary, vec![7]),
            ]
        );
    }

    #[test]
    fn exclusive_waves_never_take_an_overlapping_member() {
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [64, 64]);
        let packed = StageKind::Packed;
        plan.push(packed, [0, 0, 20, 20], 0);
        plan.push(packed, [10, 10, 20, 20], 1);
        plan.push(packed, [48, 48, 4, 4], 4);
        plan.push(packed, [56, 56, 4, 4], 5);
        assert_eq!(
            stage_items(&mut plan),
            [
                (packed, vec![0, 4, 5]),
                (packed, vec![1]),
            ]
        );
        // The grid is cleared with the plan.
        plan.push(StageKind::Ordinary, [0, 0, 64, 64], 6);
        assert_eq!(stage_items(&mut plan), [(StageKind::Ordinary, vec![6])]);
    }

    /// Overlapping trees share a read-write interval, in order, until an
    /// ordinary draw they overlap comes between.
    #[test]
    fn overlapping_read_write_edits_share_a_stage_until_another_draw_meets_them() {
        let edit = StageKind::EditReadWrite;
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [64, 64]);
        plan.push(edit, [0, 0, 8, 8], 0);
        plan.push(edit, [4, 4, 8, 8], 1);
        plan.push(StageKind::Ordinary, [6, 6, 8, 8], 2);
        plan.push(edit, [10, 10, 8, 8], 3);
        plan.push(edit, [40, 40, 8, 8], 4);
        assert_eq!(
            stage_items(&mut plan),
            [
                (edit, vec![0, 1, 4]),
                (StageKind::Ordinary, vec![2]),
                (edit, vec![3]),
            ]
        );
    }

    /// Overlapping shadows and opaque bodies share one interval until a draw
    /// that needs an ordinary pass meets them. Bodies alone stay ordinary.
    #[test]
    fn opaque_bodies_and_depth_tested_edits_share_a_stage_until_an_ordinary_draw_meets_them() {
        let (body, edit) = (StageKind::OpaqueBody, StageKind::DepthTested);
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [64, 64]);
        plan.push(body, [0, 0, 8, 8], 0);
        plan.push(edit, [4, 4, 8, 8], 1);
        plan.push(body, [6, 6, 8, 8], 2);
        plan.push(edit, [10, 10, 8, 8], 3);
        plan.push(StageKind::Ordinary, [12, 12, 8, 8], 4);
        plan.push(body, [16, 16, 8, 8], 5);
        plan.push(edit, [18, 18, 8, 8], 6);
        assert_eq!(
            stage_items(&mut plan),
            [
                (edit, vec![0, 1, 2, 3]),
                (StageKind::Ordinary, vec![4, 5]),
                (edit, vec![6]),
            ]
        );
        plan.push(body, [0, 0, 8, 8], 7);
        plan.push(StageKind::Ordinary, [4, 4, 8, 8], 8);
        plan.push(body, [40, 40, 8, 8], 9);
        assert_eq!(
            stage_items(&mut plan),
            [(StageKind::Ordinary, vec![7, 8, 9])]
        );
    }

    #[test]
    fn overlapping_lights_share_a_stage_until_another_draw_meets_them() {
        let light = StageKind::Light;
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [64, 64]);
        plan.push(light, [0, 0, 20, 20], 0);
        plan.push(light, [10, 10, 20, 20], 1);
        plan.push(StageKind::Ordinary, [12, 12, 4, 4], 2);
        plan.push(light, [14, 14, 4, 4], 3);
        assert_eq!(
            stage_items(&mut plan),
            [
                (light, vec![0, 1]),
                (StageKind::Ordinary, vec![2]),
                (light, vec![3]),
            ]
        );
    }

    #[test]
    fn overlapping_translucent_shps_share_a_stage_until_another_draw_meets_them() {
        let smoke = StageKind::TranslucentShp;
        let mut grid = crate::render::terrain_draw::StageTileGrid::default();
        let mut plan = ObjectStages::with_grid(&mut grid, [64, 64]);
        plan.push(smoke, [0, 0, 20, 20], 0);
        plan.push(smoke, [8, 8, 20, 20], 1);
        plan.push(StageKind::Ordinary, [10, 10, 4, 4], 2);
        plan.push(smoke, [12, 12, 16, 16], 3);
        plan.push(smoke, [40, 40, 16, 16], 4);
        plan.push(StageKind::Packed, [14, 14, 16, 16], 5);
        plan.push(smoke, [16, 16, 16, 16], 6);
        assert_eq!(
            stage_items(&mut plan),
            [
                (smoke, vec![0, 1, 4]),
                (StageKind::Ordinary, vec![2]),
                (smoke, vec![3]),
                (StageKind::Packed, vec![5]),
                (smoke, vec![6]),
            ]
        );
    }
}
