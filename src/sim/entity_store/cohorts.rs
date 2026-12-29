//! Entity-store access to transient, non-authoritative scheduling hints.
use super::{EntityStore, RegionKey};
pub use crate::sim::regional_cohorts::{CohortDispatchReport, RegionalCohortEvidence, RegionalCohortSchedule};

impl EntityStore {
    pub fn regional_cohort_schedule(&self) -> &RegionalCohortSchedule {
        &self.cols.regional_cohorts
    }

    /// Closed physical publication uses this only after receiver preflight.
    pub fn regional_cohort_schedule_mut(&mut self) -> &mut RegionalCohortSchedule {
        &mut self.cols.regional_cohorts
    }

    /// Only the world frame boundary supplies observations. The grouping
    /// cannot change physical owner, region address, generational slot or
    /// saved row. It is safe even if a newly created dependency was absent.
    pub fn observe_regional_cohorts(&mut self, tick: u64,
        edges: impl IntoIterator<Item = (RegionKey, RegionKey)>,
    ) {
        assert!(self.regional_storage_enabled() && self.spatial_rows_extractable(),
            "cohort observations require a regional frame boundary");
        self.cols.regional_cohorts.observe(tick, edges);
    }

    pub fn clear_regional_cohort_schedule(&mut self) {
        self.cols.regional_cohorts = RegionalCohortSchedule::default();
    }
}
