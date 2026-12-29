//! Engine-side cohort adapter. Keeps the native worker pool and log contract;
//! grouping, hysteresis and ordinal restoration live in the independent core.
pub use vera20k_spatial_core::cohorts::{CohortDispatchReport, RegionalCohortEvidence, RegionKey};
use vera20k_spatial_core::cohorts::{Edge, RegionalCohortSchedule as CoreSchedule, WorkerBackend};

pub struct NativeWorkers;
impl WorkerBackend for NativeWorkers {
    fn map_mut<T: Send, R: Send>(items: &mut [T], run: impl Fn(&mut T) -> R + Sync) -> Vec<R> {
        crate::sim::parallel::map_mut(items, run)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RegionalCohortSchedule(CoreSchedule);

impl RegionalCohortSchedule {
    pub fn core_schedule(&self) -> &CoreSchedule { &self.0 }
    pub fn sample_due(&self, tick: u64) -> bool { self.0.sample_due(tick) }
    pub fn evidence(&self) -> RegionalCohortEvidence { self.0.evidence() }
    pub fn linked_root(&self, chunk: RegionKey) -> Option<RegionKey> { self.0.linked_root(chunk) }
    pub fn observe(&mut self, tick: u64, edges: impl IntoIterator<Item = Edge>) {
        self.0.observe(tick, edges);
    }
    pub fn dispatch<T: Send, R: Send>(
        &self, jobs: Vec<T>, parallel: bool, chunk_of: impl Fn(&T) -> Option<RegionKey>,
        run: impl Fn(&mut T) -> R + Sync,
    ) -> (Vec<R>, CohortDispatchReport) {
        self.0.dispatch::<NativeWorkers, T, R>(jobs, parallel, chunk_of, run)
    }
    pub fn record_physical_dispatch(&mut self, report: CohortDispatchReport) {
        if self.0.record_physical_dispatch(report) {
            let evidence = self.0.evidence();
            log::info!("spatial_observed_cohort_physical batches={} grouped_batches={} coalesced_jobs={} jobs={} scheduled_groups={} actual_rows=true independent_frame_eligible=false",
                evidence.physical_batches, evidence.grouped_physical_batches,
                evidence.coalesced_physical_jobs, report.jobs, report.scheduled_groups);
        }
    }
}
