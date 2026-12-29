//! Scheduling hints for phases whose native read/write sets have already
//! been closed. Cohorts do not own entities, advance frames, grant access
//! or authorize a receiver. They only group physical chunk jobs on the
//! existing bounded worker pool.

pub type RegionKey = (u16, u16);
use std::collections::{BTreeMap, BTreeSet};

pub type Edge = (RegionKey, RegionKey);
/// Ordered map: every item is processed once, returns in input order, and
/// propagates panics. The caller supplies the existing bounded executor.
pub trait WorkerBackend {
    fn map_mut<T: Send, R: Send>(items: &mut [T], run: impl Fn(&mut T) -> R + Sync) -> Vec<R>;
}

const SAMPLE_INTERVAL: u64 = 8;
const EDGE_HOLD: u64 = 24;

/// No saved/hash state: an absent or stale hint changes only assignment of
/// already independent jobs. Root keys are deterministic physical chunks.
#[derive(Debug, Clone, Default)]
pub struct RegionalCohortSchedule {
    last_sample: Option<u64>,
    edges: BTreeMap<Edge, u64>,
    roots: BTreeMap<RegionKey, RegionKey>,
    evidence: RegionalCohortEvidence,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegionalCohortEvidence {
    pub samples: u64,
    pub topology_publications: u64,
    pub expired_edges: u64,
    pub held_edges: usize,
    pub linked_chunks: usize,
    pub linked_cohorts: usize,
    pub physical_batches: u64,
    pub grouped_physical_batches: u64,
    pub coalesced_physical_jobs: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CohortDispatchReport {
    pub jobs: usize,
    pub scheduled_groups: usize,
    pub coalesced_jobs: usize,
}

impl RegionalCohortSchedule {
    pub fn sample_due(&self, tick: u64) -> bool {
        self.last_sample.is_none_or(|last| tick < last || tick - last >= SAMPLE_INTERVAL)
    }

    pub fn evidence(&self) -> RegionalCohortEvidence {
        self.evidence
    }

    /// A linked chunk's scheduling key. Unlinked and unknown chunks have
    /// no grouping constraint and retain the existing per-job scheduling.
    pub fn linked_root(&self, chunk: RegionKey) -> Option<RegionKey> {
        self.roots.get(&chunk).copied()
    }

    /// Called at a completed-frame boundary, never by a receiver or worker.
    /// Merge on the next sample; retain a disappearing edge for a bounded
    /// interval to avoid rapid oscillation. Rewinding the tick discards stale
    /// scheduling history. Future dependencies still use the ordinary ordered
    /// coordinator, regardless of these hints.
    pub fn observe(&mut self, tick: u64, edges: impl IntoIterator<Item = Edge>) {
        if !self.sample_due(tick) { return; }
        if self.last_sample.is_some_and(|last| tick < last) {
            *self = Self::default();
        }
        self.last_sample = Some(tick);
        self.evidence.samples += 1;
        for (a, b) in edges {
            if a != b {
                let edge = if a < b { (a, b) } else { (b, a) };
                self.edges.insert(edge, tick);
            }
        }
        let old_len = self.edges.len();
        self.edges.retain(|_, last| tick.saturating_sub(*last) < EDGE_HOLD);
        self.evidence.expired_edges += (old_len - self.edges.len()) as u64;

        // Deterministic connected components, linear in the retained
        // graph (apart from ordered-map access). No all-pairs expansion.
        let mut neighbours = BTreeMap::<RegionKey, Vec<RegionKey>>::new();
        for &(a, b) in self.edges.keys() {
            neighbours.entry(a).or_default().push(b);
            neighbours.entry(b).or_default().push(a);
        }
        let mut remaining: BTreeSet<_> = neighbours.keys().copied().collect();
        let mut roots = BTreeMap::new();
        let mut groups = 0;
        while let Some(root) = remaining.pop_first() {
            groups += 1;
            let mut stack = vec![root];
            while let Some(region) = stack.pop() {
                roots.insert(region, root);
                for &other in &neighbours[&region] {
                    if remaining.remove(&other) {
                        stack.push(other);
                    }
                }
            }
        }
        if self.roots != roots {
            self.evidence.topology_publications += 1;
            self.roots = roots;
        }
        self.evidence.held_edges = self.edges.len();
        self.evidence.linked_chunks = self.roots.len();
        self.evidence.linked_cohorts = groups;
    }

    /// Execute jobs that the caller has ALREADY proven independent. Group
    /// linked physical chunks in one invocation on one worker (including
    /// separate planner chunks of the same tile). Preserve original result
    /// ordinals and perform no cross-job callbacks. Unknown chunks and
    /// unlinked jobs remain independent scratch/work units, not frame grants.
    pub fn dispatch<B: WorkerBackend, T: Send, R: Send>(
        &self,
        mut jobs: Vec<T>,
        parallel: bool,
        chunk_of: impl Fn(&T) -> Option<RegionKey>,
        run: impl Fn(&mut T) -> R + Sync,
    ) -> (Vec<R>, CohortDispatchReport) {
        let count = jobs.len();
        let direct = CohortDispatchReport { jobs: count, scheduled_groups: count, coalesced_jobs: 0 };
        if self.roots.is_empty() || count < 2 {
            let values = if parallel && count > 1 {
                B::map_mut(&mut jobs, run)
            } else { jobs.iter_mut().map(run).collect() };
            return (values, direct);
        }
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Key {
            Linked(RegionKey),
            Solo(usize),
        }
        let mut grouped = BTreeMap::<Key, Vec<(usize, T)>>::new();
        for (ordinal, job) in jobs.into_iter().enumerate() {
            let key = chunk_of(&job).and_then(|chunk| self.linked_root(chunk))
                .map_or(Key::Solo(ordinal), Key::Linked);
            grouped.entry(key).or_default().push((ordinal, job));
        }
        let mut groups: Vec<_> = grouped.into_values().collect();
        let report = CohortDispatchReport {
            jobs: count,
            scheduled_groups: groups.len(),
            coalesced_jobs: count - groups.len(),
        };
        let execute = |group: &mut Vec<(usize, T)>| -> Vec<(usize, R)> {
            group.iter_mut().map(|(i, job)| (*i, run(job))).collect()
        };
        let completed: Vec<_> = if parallel && groups.len() > 1 {
            B::map_mut(&mut groups, execute)
        } else { groups.iter_mut().map(execute).collect() };
        let mut values: Vec<Option<R>> = (0..count).map(|_| None).collect();
        for (i, value) in completed.into_iter().flatten() {
            assert!(values[i].replace(value).is_none(), "duplicate cohort result");
        }
        (values.into_iter().map(|r| r.expect("complete cohort result")).collect(), report)
    }

    pub fn record_physical_dispatch(&mut self, report: CohortDispatchReport) -> bool {
        if report.jobs == 0 || self.last_sample.is_none() { return false; }
        self.evidence.physical_batches += 1;
        self.evidence.grouped_physical_batches += u64::from(report.coalesced_jobs > 0);
        self.evidence.coalesced_physical_jobs += report.coalesced_jobs as u64;
        report.coalesced_jobs > 0 && (self.evidence.grouped_physical_batches == 1
            || self.evidence.grouped_physical_batches % 120 == 0)
    }
}
