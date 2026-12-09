//! Cells whose presentation must refresh after a runtime map change.

use std::collections::{BTreeMap, BTreeSet};

use crate::sim::intern::InternedId;

/// Native Radar_Cell and RefreshRadar requests, keyed by the represented
/// PlayerPtr who raised them. The minimap projects them into its own pixels.
#[derive(Debug, Default, Clone)]
pub struct RadarVisibilityMarks {
    cells: BTreeMap<InternedId, BTreeSet<(u16, u16)>>,
    full: BTreeSet<InternedId>,
}

impl RadarVisibilityMarks {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.full.is_empty()
    }

    #[inline]
    pub fn merge(&mut self, incoming: Self) {
        for (viewer, cells) in incoming.cells {
            self.cells.entry(viewer).or_default().extend(cells);
        }
        self.full.extend(incoming.full);
    }

    #[inline]
    pub fn add_refreshes(&mut self, viewers: BTreeSet<InternedId>) {
        self.full.extend(viewers);
    }

    /// Consume this view's requests. A later view change builds a new image
    /// from that view's world, so no earlier viewer's requests carry over.
    #[inline]
    pub fn take_for(self, viewer: Option<InternedId>) -> (bool, BTreeSet<(u16, u16)>) {
        let mut marks = self;
        let Some(viewer) = viewer else {
            return (false, BTreeSet::new());
        };
        (
            marks.full.contains(&viewer),
            marks.cells.remove(&viewer).unwrap_or_default(),
        )
    }
}

/// Radar and tactical redraw marks for runtime cell changes.
///
/// Radar: cells whose minimap terrain pixel must refresh. The client drains
/// the pending batch once per frame into the minimap's own backlog
/// (`render::radar::RadarTerrainBacklog`), which keeps it until an upload
/// completes, so presentation never writes simulation state. Active
/// `RadarClass` dirty processing at `0x00655250` drains and clears its
/// retained cell list the same way.
///
/// Tactical: the cells native marks for a tactical redraw. VERA's tactical
/// view rebuilds every frame and never reads them, so only test builds keep
/// them, as evidence of a path's native marks.
///
/// Both are presentation handoff state: not saved and not in `state_hash`.
#[derive(Debug, Default, Clone)]
pub struct DirtyCells {
    radar: Vec<(u16, u16)>,
    radar_generation: u64,
    /// Membership of `radar`, so a whole-map reveal needs no list scan.
    radar_index: BTreeSet<(u16, u16)>,
    radar_visibility: RadarVisibilityMarks,
    #[cfg(any(test, feature = "test-support"))]
    tactical: Vec<(u16, u16)>,
}

impl DirtyCells {
    /// The pending radar batch.
    #[inline]
    pub fn radar(&self) -> &[(u16, u16)] {
        &self.radar
    }

    /// Advances whenever a cell joins the pending radar batch.
    #[inline]
    pub fn radar_generation(&self) -> u64 {
        self.radar_generation
    }

    /// Appends each cell not yet in the pending radar batch. The generation
    /// advances once if any cell was new.
    #[inline]
    pub fn mark_radar(&mut self, cells: impl IntoIterator<Item = (u16, u16)>) {
        let mut changed = false;
        for cell in cells {
            if self.radar_index.insert(cell) {
                self.radar.push(cell);
                changed = true;
            }
        }
        if changed {
            self.radar_generation = self.radar_generation.wrapping_add(1);
        }
    }

    /// Hands the pending radar batch to its consumer and empties it. The
    /// generation stays: it still counts every batch that gained a cell.
    #[inline]
    pub fn take_radar(&mut self) -> Vec<(u16, u16)> {
        self.radar_index.clear();
        std::mem::take(&mut self.radar)
    }

    #[inline]
    pub fn mark_radar_visibility(&mut self, viewer: InternedId, cell: (u16, u16)) {
        self.radar_visibility
            .cells
            .entry(viewer)
            .or_default()
            .insert(cell);
    }

    #[inline]
    pub fn has_radar_visibility(&self) -> bool {
        !self.radar_visibility.is_empty()
    }

    #[inline]
    pub fn take_radar_visibility(&mut self) -> RadarVisibilityMarks {
        std::mem::take(&mut self.radar_visibility)
    }

    /// Native's tactical redraw mark for `cell`. Every call is kept in order,
    /// so wall paths can be compared with native visit histories.
    #[inline]
    pub fn mark_tactical(&mut self, cell: (u16, u16)) {
        #[cfg(any(test, feature = "test-support"))]
        self.tactical.push(cell);
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = cell;
    }

    /// A tactical mark for the paths whose evidence records each cell once:
    /// tiberium placement and reduction, the ore anim arm and a placement
    /// footprint.
    #[inline]
    pub fn mark_tactical_once(&mut self, cell: (u16, u16)) {
        #[cfg(any(test, feature = "test-support"))]
        if !self.tactical.contains(&cell) {
            self.tactical.push(cell);
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = cell;
    }

    /// Marks `cell` for both radar and tactical redraw.
    #[inline]
    pub fn mark_cell(&mut self, cell: (u16, u16)) {
        self.mark_tactical(cell);
        self.mark_radar([cell]);
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn tactical_for_test(&self) -> &[(u16, u16)] {
        &self.tactical
    }

    /// Fixture reset between test phases; the generation stays.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn clear_radar_for_test(&mut self) {
        self.radar.clear();
        self.radar_index.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn clear_tactical_for_test(&mut self) {
        self.tactical.clear();
    }
}
