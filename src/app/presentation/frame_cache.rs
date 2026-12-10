//! Cached [`PresentationFrame`] capture owner for the running match
//! (`Layer::Presentation`).
//!
//! Kept disjoint from [`SimHost`] (`Layer::Match`) so simulation ownership
//! carries no presentation types. Staleness is impossible by construction:
//! [`SimHost`] bumps its monotonic `world_generation` on every write, reclaim,
//! install, and teardown, and bumps `scenario_generation` whenever a scenario
//! is installed or removed.

use std::sync::Arc;

use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::frame::{LocalLooks, PresentationFrame};
use crate::app::sidebar_projection::SidebarTypes;
use crate::render::locomotor_visual::HighTerrainLift;
use crate::util::time::{Duration, Instant};

struct CapturedFrame {
    world_gen: u64,
    scenario_gen: u64,
    frame: Arc<PresentationFrame>,
    capture: Option<Duration>,
}

#[derive(Default)]
struct CachedSlot {
    frame: Option<CapturedFrame>,
    /// Scenario generation that `sidebar_types` belongs to; a mismatch clears
    /// the asked types automatically when a new scenario installs.
    sidebar_scenario_gen: u64,
    /// Every object type the local sidebar has asked of this scenario's
    /// frames (`ask_sidebar_types`), which each frame answers.
    sidebar_types: SidebarTypes,
    capture_time: Duration,
    captures: u32,
}

impl CachedSlot {
    fn sync_scenario(&mut self, scenario_gen: u64) {
        if self.sidebar_scenario_gen != scenario_gen {
            self.sidebar_types = SidebarTypes::default();
            self.sidebar_scenario_gen = scenario_gen;
        }
    }

    fn retire_frame(&mut self) {
        if let Some(mut captured) = self.frame.take() {
            if let Some(took) = captured.capture.take() {
                self.capture_time += took;
                self.captures += 1;
            }
            captured.frame.retire();
        }
    }
}

/// Presentation-layer cache of [`PresentationFrame`] snapshots for [`SimHost`].
pub(crate) struct PresentationFrameCache {
    slot: std::cell::RefCell<CachedSlot>,
    /// Whether frames capture VERA's Convenience Help status rows
    /// (`show_status_rows`); off, the capture skips them.
    status_rows: bool,
    /// The client modules' local looks of objects (`set_local_looks`).
    local_looks: LocalLooks,
    /// Whether frames capture the status templates' amounts
    /// (`capture_status_amounts`).
    status_amounts: bool,
    /// Where frames place buildings on high terrain: the config's
    /// `[graphics] high_terrain_building_lift`, given at start-up and never
    /// changed after.
    high_terrain_lift: HighTerrainLift,
}

impl Default for PresentationFrameCache {
    fn default() -> Self {
        Self::new(HighTerrainLift::Native)
    }
}

impl PresentationFrameCache {
    pub(crate) fn new(high_terrain_lift: HighTerrainLift) -> Self {
        Self {
            slot: Default::default(),
            status_rows: false,
            local_looks: LocalLooks::default(),
            status_amounts: false,
            high_terrain_lift,
        }
    }

    /// What drawing reads of the objects: the frame the lent tick started
    /// from, else the home world's, captured on its first read since the
    /// last write.
    pub(crate) fn frame(&self, host: &SimHost) -> Option<Arc<PresentationFrame>> {
        let mut slot = self.slot.borrow_mut();
        if host.is_lent() {
            return slot.frame.as_ref().map(|captured| Arc::clone(&captured.frame));
        }
        let runtime = host.home_runtime()?;
        let world_gen = host.world_generation();
        let scenario_gen = host.scenario_generation();
        slot.sync_scenario(scenario_gen);
        if let Some(captured) = slot.frame.as_ref()
            && captured.world_gen == world_gen
            && captured.scenario_gen == scenario_gen
        {
            return Some(Arc::clone(&captured.frame));
        }
        slot.retire_frame();
        let started = Instant::now();
        let frame = Arc::new(PresentationFrame::capture_with_looks(
            runtime,
            &slot.sidebar_types,
            self.status_rows,
            &self.local_looks,
            self.status_amounts,
            self.high_terrain_lift,
        ));
        let capture = Some(started.elapsed());
        slot.frame = Some(CapturedFrame {
            world_gen,
            scenario_gen,
            frame: Arc::clone(&frame),
            capture,
        });
        Some(frame)
    }

    /// Capture the frame of the home world before a draw, and in debug
    /// builds its Display members and the world copy too, so every draw reads
    /// a lent tick's view of the world. A lent runtime keeps the frame its
    /// tick found.
    pub(crate) fn ensure_frame(&mut self, host: &mut SimHost) {
        if host.is_lent() {
            return;
        }
        let frame = self.frame(host);
        if cfg!(debug_assertions)
            && let Some(frame) = frame
        {
            if let Some(runtime) = host.home_runtime() {
                frame.display_members(&runtime.simulation);
            }
            host.ensure_presentation_copy();
        }
    }

    /// Reclaim any prior lent job, capture the frame and Display members of
    /// the current home world, and prepare the world presentation copy before
    /// lending a tick to the simulation thread.
    pub(crate) fn prepare_lend(&mut self, host: &mut SimHost) {
        host.reclaim_for_lend();
        let Some(frame) = self.frame(host) else {
            return;
        };
        if let Some(runtime) = host.home_runtime() {
            frame.display_members(&runtime.simulation);
        }
        host.ensure_presentation_copy();
    }

    /// Have every frame of this scenario answer the local sidebar's `types`
    /// too (`SidebarModel::asked_types`). A home frame captured without one of
    /// them is dropped, so the next read captures it; a lent tick's frame
    /// stands, as the sidebar adds types only from a tick that has come back.
    pub(crate) fn ask_sidebar_types(&mut self, host: &SimHost, types: &SidebarTypes) {
        let slot = self.slot.get_mut();
        slot.sync_scenario(host.scenario_generation());
        if slot.sidebar_types.covers(types) {
            return;
        }
        slot.sidebar_types = slot.sidebar_types.union(types);
        if !host.is_lent() {
            slot.retire_frame();
        }
    }

    /// Have frames carry the client modules' local looks of objects
    /// (`ui_modules`, `Decoration`). A home frame captured with others is
    /// dropped; a lent tick's frame stands until the tick comes back.
    pub(crate) fn set_local_looks(&mut self, host: &SimHost, looks: LocalLooks) {
        if self.local_looks == looks {
            return;
        }
        self.local_looks = looks;
        if !host.is_lent() {
            self.slot.get_mut().retire_frame();
        }
    }

    /// Have frames capture the amounts the client modules' status templates
    /// read (`ui_modules::status`), or stop.
    pub(crate) fn capture_status_amounts(&mut self, host: &SimHost, on: bool) {
        if self.status_amounts == on {
            return;
        }
        self.status_amounts = on;
        if !host.is_lent() {
            self.slot.get_mut().retire_frame();
        }
    }

    /// Have frames capture VERA's Convenience Help status rows, or stop.
    pub(crate) fn show_status_rows(&mut self, host: &SimHost, on: bool) {
        if self.status_rows == on {
            return;
        }
        self.status_rows = on;
        if !host.is_lent() {
            self.slot.get_mut().retire_frame();
        }
    }
}
