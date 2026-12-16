//! Cached [`PresentationFrame`] capture owner for the running match
//! (`Layer::Presentation`).
//!
//! Kept disjoint from [`SimHost`] (`Layer::Match`) so simulation ownership
//! carries no presentation types. Staleness is impossible by construction:
//! [`SimHost`] bumps its monotonic `world_generation` on every write, reclaim,
//! install, and teardown, and bumps `scenario_generation` whenever a scenario
//! is installed or removed.

use std::sync::Arc;

use crate::app::match_runtime::sim_host::{LendPreparation, SimHost};
use crate::app::presentation::frame::{FrameStorage, LocalLooks, PresentationFrame};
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

    fn retire_frame(&mut self) -> FrameStorage {
        let Some(captured) = self.frame.take() else {
            return FrameStorage::default();
        };
        if let Some(took) = captured.capture {
            self.capture_time += took;
            self.captures += 1;
        }
        captured.frame.retire()
    }
}

/// Presentation-layer cache of [`PresentationFrame`] snapshots for [`SimHost`].
pub struct PresentationFrameCache {
    slot: std::cell::RefCell<CachedSlot>,
    /// Whether frames capture VERA's Convenience Help status rows
    /// (`show_status_rows`); off, the capture skips them.
    status_rows: bool,
    /// The client modules' local looks of objects (`set_local_looks`).
    local_looks: LocalLooks,
    /// Whether frames capture the status templates' amounts
    /// (`capture_status_amounts`).
    status_amounts: bool,
    /// Scan for the local player's planning graph only in Planning Mode.
    capture_planning: bool,
    traced_actor: Option<u64>,
    /// Collect base providers only while the placement outline can draw.
    capture_build_area: bool,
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
            capture_planning: false,
            traced_actor: None,
            capture_build_area: false,
            high_terrain_lift,
        }
    }

    /// What drawing reads of the objects: the frame the lent tick started
    /// from, else the home world's, captured on its first read since the
    /// last write.
    pub fn frame(&self, host: &SimHost) -> Option<Arc<PresentationFrame>> {
        let mut slot = self.slot.borrow_mut();
        if host.is_lent() {
            return slot.frame.as_ref().map(|captured| Arc::clone(&captured.frame));
        }
        let scenario_gen = host.scenario_generation();
        slot.sync_scenario(scenario_gen);
        let Some(runtime) = host.home_runtime() else {
            slot.retire_frame();
            return None;
        };
        let world_gen = host.world_generation();
        if let Some(captured) = slot.frame.as_ref()
            && captured.world_gen == world_gen
            && captured.scenario_gen == scenario_gen
        {
            return Some(Arc::clone(&captured.frame));
        }
        let previous = slot.retire_frame();
        let started = Instant::now();
        let mut frame = PresentationFrame::capture_with_looks(
            previous,
            runtime,
            &slot.sidebar_types,
            self.status_rows,
            &self.local_looks,
            self.status_amounts,
            self.capture_planning,
            self.high_terrain_lift,
        );
        if self.capture_build_area {
            frame.capture_build_area(runtime);
        }
        if let Some(id) = self.traced_actor
            && let Some(actor) = runtime.simulation.entities().get(id)
        {
            frame.traced = Some((
                id,
                crate::app::match_diagnostics::ActorMotionObservation::read(
                    &runtime.simulation,
                    actor,
                ),
            ));
        }
        let frame = Arc::new(frame);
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

    /// Explicitly retire any cached presentation frame (for example when an
    /// outgoing world is removed with no replacement).
    pub(crate) fn retire_frame(&mut self) {
        self.slot.get_mut().retire_frame();
    }

    /// Reclaim any prior lent job, capture the frame and Display members of
    /// the current home world, and prepare the world presentation copy before
    /// lending a tick to the simulation thread. Returns the measured
    /// main-thread preparation cost, accumulated frame-capture counters, and
    /// already-derived per-factory slots for [`SimHost::lend_prepared`].
    pub fn prepare_lend(&mut self, host: &mut SimHost) -> LendPreparation {
        host.reclaim_for_lend();
        let started = Instant::now();
        let Some(frame) = self.frame(host) else {
            return LendPreparation::default();
        };
        let factory_slots = if let Some(runtime) = host.home_runtime() {
            frame.display_members(&runtime.simulation);
            runtime
                .resources
                .rules
                .general
                .per_factory_queues
                .then(|| {
                    frame
                        .scene
                        .ui
                        .sidebar()
                        .map_or_else(Vec::new, |sidebar| sidebar.factory_slots.clone())
                })
        } else {
            None
        };
        host.ensure_presentation_copy();
        let prepare_cost = started.elapsed();
        let slot = self.slot.get_mut();
        if let Some(captured) = slot.frame.as_mut()
            && let Some(took) = captured.capture.take()
        {
            slot.capture_time += took;
            slot.captures += 1;
        }
        let frame_capture_time = std::mem::take(&mut slot.capture_time);
        let frame_captures = std::mem::take(&mut slot.captures);
        LendPreparation {
            prepare_cost,
            frame_capture_time,
            frame_captures,
            factory_slots,
        }
    }

    /// Have every frame of this scenario answer the local sidebar's `types`
    /// too (`SidebarModel::asked_types`). A home frame captured without one of
    /// them is dropped, so the next read captures it; a lent tick's frame
    /// stands, as the sidebar adds types only from a tick that has come back.
    pub fn ask_sidebar_types(&mut self, host: &SimHost, types: &SidebarTypes) {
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

    /// Newly requested data needs a fresh frame, even when paused. A
    /// borrowed picture remains valid until the simulation returns.
    pub(crate) fn request(
        &mut self,
        host: &SimHost,
        build_area: bool,
        planning: bool,
        actor: Option<u64>,
    ) {
        let missing = (build_area && !self.capture_build_area)
            || (planning && !self.capture_planning)
            || (actor.is_some() && self.traced_actor != actor);
        if missing && !host.is_lent() {
            self.slot.get_mut().retire_frame();
        }
        self.capture_build_area = build_area;
        self.capture_planning = planning;
        self.traced_actor = actor;
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::sim::runtime::SimRuntime;
    use crate::sim::world::Simulation;

    #[test]
    fn removing_world_retires_cached_presentation_frame() {
        let mut host = SimHost::without_drivers_for_test();
        let cache = PresentationFrameCache::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::with_seed(1))));
        let first = cache.frame(&host).expect("frame captured for home world");
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_some(), "cache retains frame while world is installed");

        let _removed = host.take_runtime();
        assert!(cache.frame(&host).is_none());
        assert!(
            weak.upgrade().is_none(),
            "reading frame() after take_runtime() retires the outgoing world's PresentationFrame"
        );
    }

    #[test]
    fn prepare_lend_measures_cost_and_counts_capture_for_lend_prepared() {
        let mut host = SimHost::without_drivers_for_test();
        let mut cache = PresentationFrameCache::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::with_seed(2))));

        let prep = cache.prepare_lend(&mut host);
        assert_eq!(prep.frame_captures, 1);
        assert!(host.lend_prepared(Box::new(|_| Box::new(())), prep));
        assert!(host.take_job_result().is_some());
        assert!(
            host.lend_cost().is_some(),
            "lend_prepared records main-thread lend cost including preparation"
        );
    }

    #[test]
    fn planning_graph_is_skipped_while_inactive_and_captured_when_enabled() {
        let mut sim = Simulation::with_seed(3);
        let owner = sim.intern("Americans");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let mut host = SimHost::without_drivers_for_test();
        let mut cache = PresentationFrameCache::default();
        host.install(Some(SimRuntime::from_simulation(sim)));

        let inactive = cache.frame(&host).expect("frame captured");
        assert!(
            inactive.scene.planning.is_none(),
            "planning graph must be skipped while Planning Mode is off"
        );

        cache.request(&host, false, true, None);
        let active = cache.frame(&host).expect("frame recaptured");
        assert!(!Arc::ptr_eq(&inactive, &active));
        assert!(
            inactive.scene.planning.is_none(),
            "a held frame is immutable"
        );
        assert!(
            active
                .scene
                .planning
                .as_ref()
                .is_some_and(|graph| graph.viewer == owner),
            "enabling planning capture retires the cached home frame and populates the graph"
        );

        cache.request(&host, false, false, None);
        // Re-capturing after a write skips planning again.
        host.write_sim(crate::app::match_runtime::sim_host::SimWrite::Command);
        let after = cache.frame(&host).expect("frame recaptured after write");
        assert!(after.scene.planning.is_none());
    }
}
