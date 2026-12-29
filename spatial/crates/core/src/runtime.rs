//! Pure coordinator/commit-barrier contract for persistent regional frames.
//! It does not own native game state or execute receivers; the native adapter
//! must supply exact worksets and real receiver results. A failed frame is
//! poisoned and can never be published or retried as a whole tick.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuntimeRegionId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    RegionalSerial,
    RegionalParallel { workers: u8 },
}

impl ExecutionMode {
    pub fn is_parallel(self) -> bool {
        matches!(self, Self::RegionalParallel { workers } if workers > 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameKey {
    pub session: u64,
    pub execute_tick: u64,
    pub binary_frame: u32,
    pub epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionWork {
    pub region: RuntimeRegionId,
    pub workset: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionResult {
    pub key: FrameKey,
    pub region: RuntimeRegionId,
    /// Exact native eligible workset observed by the real receiver.
    pub visited: Vec<u64>,
    /// Actual authoritative object writes; every write must belong to this workset.
    pub writes: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedFrame {
    pub key: FrameKey,
    pub mode: ExecutionMode,
    pub results: Vec<RegionResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidKey,
    InvalidRegion,
    DuplicateRegion,
    DuplicateWorkKey,
    UnknownRegion,
    WrongFrame,
    DuplicateResult,
    WrongWorkset,
    CrossOwnerWrite,
    MissingReceipt,
    TailNotDone,
    WrongState,
    StaleTick,
    SessionChanged,
    Poisoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Collecting,
    TailPending,
    Finalized,
    Poisoned,
}

#[derive(Debug)]
pub struct FrameCoordinator {
    session: Option<u64>,
    last_tick: Option<u64>,
    last_epoch: u64,
    state: State,
    key: Option<FrameKey>,
    mode: Option<ExecutionMode>,
    work: BTreeMap<RuntimeRegionId, BTreeSet<u64>>,
    received: BTreeMap<RuntimeRegionId, RegionResult>,
}

impl Default for FrameCoordinator {
    fn default() -> Self {
        Self {
            session: None,
            last_tick: None,
            last_epoch: 0,
            state: State::Idle,
            key: None,
            mode: None,
            work: BTreeMap::new(),
            received: BTreeMap::new(),
        }
    }
}

impl FrameCoordinator {
    pub fn new() -> Self { Self::default() }

    pub fn state(&self) -> &'static str {
        match self.state {
            State::Idle => "idle",
            State::Collecting => "collecting",
            State::TailPending => "tail_pending",
            State::Finalized => "finalized",
            State::Poisoned => "poisoned",
        }
    }

    pub fn poisoned(&self) -> bool { self.state == State::Poisoned }

    /// Begin one native frame's region execution. The caller supplies the
    /// exact native worksets after native admission; empty regions are legal
    /// and must still return an (empty) result.
    pub fn begin(
        &mut self,
        key: FrameKey,
        mode: ExecutionMode,
        regions: impl IntoIterator<Item = RegionWork>,
    ) -> Result<(), RuntimeError> {
        if self.state == State::Poisoned { return Err(RuntimeError::Poisoned); }
        // A finalized frame must be published (which returns the
        // coordinator to Idle) before another frame may begin. Starting a
        // new frame in Finalized would overwrite the not-yet-published
        // committed frame.
        if self.state != State::Idle {
            return Err(RuntimeError::WrongState);
        }
        if key.session == 0 || key.epoch == 0 { return Err(RuntimeError::InvalidKey); }
        if let Some(session) = self.session && session != key.session {
            return Err(RuntimeError::SessionChanged);
        }
        if key.epoch < self.last_epoch { return Err(RuntimeError::InvalidKey); }
        if let Some(last) = self.last_tick && key.execute_tick <= last {
            return Err(RuntimeError::StaleTick);
        }
        let mut work = BTreeMap::new();
        let mut seen_keys = BTreeSet::new();
        for region_work in regions {
            let region = region_work.region;
            if work.contains_key(&region) {
                return Err(RuntimeError::DuplicateRegion);
            }
            work.insert(region, BTreeSet::new());
            let slot = work.get_mut(&region).expect("inserted region");
            for id in region_work.workset {
                if !seen_keys.insert(id) || !slot.insert(id) {
                    return Err(RuntimeError::DuplicateWorkKey);
                }
            }
        }
        if work.is_empty() { return Err(RuntimeError::InvalidRegion); }
        self.session = Some(key.session);
        self.last_epoch = key.epoch;
        self.key = Some(key);
        self.mode = Some(mode);
        self.work = work;
        self.received.clear();
        self.state = State::Collecting;
        Ok(())
    }

    /// Accept exactly one real native result for one region. Any mismatch or
    /// duplicate is a fatal frame error and poisons the session.
    pub fn accept(&mut self, result: RegionResult) -> Result<(), RuntimeError> {
        if self.state == State::Poisoned { return Err(RuntimeError::Poisoned); }
        if self.state != State::Collecting { return Err(RuntimeError::WrongState); }
        let Some(key) = self.key else { return Err(RuntimeError::WrongFrame); };
        let Some(planned) = self.work.get(&result.region) else {
            self.state = State::Poisoned;
            return Err(RuntimeError::UnknownRegion);
        };
        if result.key != key {
            self.state = State::Poisoned;
            return Err(RuntimeError::WrongFrame);
        }
        if self.received.contains_key(&result.region) {
            self.state = State::Poisoned;
            return Err(RuntimeError::DuplicateResult);
        }
        let visited: BTreeSet<u64> = result.visited.iter().copied().collect();
        if visited.len() != result.visited.len() || &visited != planned {
            self.state = State::Poisoned;
            return Err(RuntimeError::WrongWorkset);
        }
        let mut writes = BTreeSet::new();
        for id in &result.writes {
            if !planned.contains(id) || !writes.insert(*id) {
                self.state = State::Poisoned;
                return Err(RuntimeError::CrossOwnerWrite);
            }
        }
        self.received.insert(result.region, result);
        if self.received.len() == self.work.len() {
            self.state = State::TailPending;
        }
        Ok(())
    }

    /// Mark native tail (pending-delete/overlay/nav/hash/collect) complete.
    /// Publication is allowed only after every region and the tail completed.
    pub fn finish_tail(&mut self) -> Result<(), RuntimeError> {
        if self.state == State::Poisoned { return Err(RuntimeError::Poisoned); }
        if self.state == State::Collecting { return Err(RuntimeError::MissingReceipt); }
        if self.state != State::TailPending { return Err(RuntimeError::WrongState); }
        self.state = State::Finalized;
        Ok(())
    }

    /// Publish only a fully finalized frame. A poisoned/incomplete frame returns
    /// None and leaves the last committed frame untouched.
    pub fn publish(&mut self) -> Option<CommittedFrame> {
        if self.state != State::Finalized { return None; }
        let key = self.key?;
        let mode = self.mode?;
        let results: Vec<RegionResult> = self.received.values().cloned().collect();
        self.state = State::Idle;
        self.work.clear();
        self.received.clear();
        self.key = None;
        self.mode = None;
        if let Some(key) = Some(key) { self.last_tick = Some(key.execute_tick); }
        Some(CommittedFrame { key, mode, results })
    }

    /// After a write error/unknown receiver state: join/cancel workers elsewhere;
    /// this coordinator never publishes or retries the partial frame.
    pub fn poison(&mut self) { self.state = State::Poisoned; }

    /// Explicitly record a tail/publication failure as fatal.
    pub fn fail_tail(&mut self) {
        if self.state != State::Poisoned { self.state = State::Poisoned; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(tick: u64) -> FrameKey {
        FrameKey { session: 7, execute_tick: tick, binary_frame: u32::MAX, epoch: 1 }
    }

    fn work(a: u32, ids: &[u64]) -> RegionWork {
        RegionWork { region: RuntimeRegionId(a), workset: ids.to_vec() }
    }

    fn result(key: FrameKey, region: u32, visited: &[u64], writes: &[u64]) -> RegionResult {
        RegionResult { key, region: RuntimeRegionId(region), visited: visited.to_vec(), writes: writes.to_vec() }
    }

    #[test]
    fn spatial_runtime_three_way_commit_requires_all_receipts_and_empty_owner() {
        let mut coordinator = FrameCoordinator::new();
        let frame = key(10);
        coordinator.begin(frame, ExecutionMode::RegionalSerial, [work(1, &[10]), work(2, &[])]).unwrap();
        coordinator.accept(result(frame, 1, &[10], &[10])).unwrap();
        assert_eq!(coordinator.finish_tail(), Err(RuntimeError::MissingReceipt));
        assert!(coordinator.publish().is_none());
        coordinator.accept(result(frame, 2, &[], &[])).unwrap();
        coordinator.finish_tail().unwrap();
        let committed = coordinator.publish().unwrap();
        assert_eq!(committed.key, frame);
        assert_eq!(committed.results.len(), 2);
        assert_eq!(committed.results[1].region, RuntimeRegionId(2));
    }

    #[test]
    fn spatial_runtime_reverse_completion_order_same_commit_and_tick_wrap() {
        let mut a = FrameCoordinator::new();
        let mut b = FrameCoordinator::new();
        let frame = key(11);
        for c in [&mut a, &mut b] {
            c.begin(frame, ExecutionMode::RegionalParallel { workers: 2 }, [work(1, &[1, 2]), work(2, &[3])]).unwrap();
        }
        a.accept(result(frame, 1, &[1, 2], &[2])).unwrap();
        a.accept(result(frame, 2, &[3], &[3])).unwrap();
        b.accept(result(frame, 2, &[3], &[3])).unwrap();
        b.accept(result(frame, 1, &[1, 2], &[2])).unwrap();
        a.finish_tail().unwrap();
        b.finish_tail().unwrap();
        assert_eq!(a.publish(), b.publish());
        let next = FrameKey { execute_tick: 12, binary_frame: 0, ..frame };
        a.begin(next, ExecutionMode::RegionalSerial, [work(1, &[])]).unwrap();
        assert_eq!(a.finish_tail(), Err(RuntimeError::MissingReceipt));
    }

    #[test]
    fn spatial_runtime_poison_blocks_publish_and_retry() {
        let mut coordinator = FrameCoordinator::new();
        let frame = key(20);
        coordinator.begin(frame, ExecutionMode::RegionalParallel { workers: 4 }, [work(1, &[7]), work(2, &[8])]).unwrap();
        assert_eq!(coordinator.accept(result(frame, 1, &[7], &[7])), Ok(()));
        assert_eq!(coordinator.accept(result(frame, 1, &[7], &[7])), Err(RuntimeError::DuplicateResult));
        assert!(coordinator.poisoned());
        assert!(coordinator.publish().is_none());
        assert_eq!(coordinator.finish_tail(), Err(RuntimeError::Poisoned));
        assert_eq!(coordinator.begin(frame, ExecutionMode::RegionalSerial, [work(1, &[])]), Err(RuntimeError::Poisoned));
    }

    #[test]
    fn spatial_runtime_rejects_cross_owner_write_and_stale_tick() {
        let mut coordinator = FrameCoordinator::new();
        let frame = key(30);
        coordinator.begin(frame, ExecutionMode::RegionalSerial, [work(1, &[1]), work(2, &[2])]).unwrap();
        assert_eq!(coordinator.accept(result(frame, 1, &[1], &[2])), Err(RuntimeError::CrossOwnerWrite));
        assert!(coordinator.poisoned());
        let mut fresh = FrameCoordinator::new();
        fresh.begin(frame, ExecutionMode::RegionalSerial, [work(1, &[])]).unwrap();
        fresh.accept(result(frame, 1, &[], &[])).unwrap();
        fresh.finish_tail().unwrap();
        assert!(fresh.publish().is_some());
        assert_eq!(fresh.begin(frame, ExecutionMode::RegionalSerial, [work(1, &[])]), Err(RuntimeError::StaleTick));
    }

    #[test]
    fn spatial_runtime_rejects_duplicate_region_including_empty_workset() {
        let mut coordinator = FrameCoordinator::new();
        let frame = key(40);
        // Empty worksets still occupy a region slot and must be unique.
        assert_eq!(
            coordinator.begin(
                frame,
                ExecutionMode::RegionalSerial,
                [work(1, &[]), work(1, &[])],
            ),
            Err(RuntimeError::DuplicateRegion)
        );
        assert_eq!(coordinator.state(), "idle");
        assert_eq!(
            coordinator.begin(
                frame,
                ExecutionMode::RegionalSerial,
                [work(1, &[1]), work(1, &[2])],
            ),
            Err(RuntimeError::DuplicateRegion)
        );
        assert_eq!(coordinator.state(), "idle");
        // A duplicate work key across different regions is still a work error.
        assert_eq!(
            coordinator.begin(
                frame,
                ExecutionMode::RegionalSerial,
                [work(1, &[5]), work(2, &[5])],
            ),
            Err(RuntimeError::DuplicateWorkKey)
        );
        assert_eq!(coordinator.state(), "idle");
        // Distinct empty regions remain legal and await their receipts.
        coordinator
            .begin(
                frame,
                ExecutionMode::RegionalSerial,
                [work(1, &[]), work(2, &[])],
            )
            .unwrap();
        assert_eq!(coordinator.state(), "collecting");
    }

    #[test]
    fn spatial_runtime_begin_requires_publish_before_next_frame() {
        let mut coordinator = FrameCoordinator::new();
        let first = key(50);
        coordinator.begin(first, ExecutionMode::RegionalSerial, [work(1, &[1])]).unwrap();
        coordinator.accept(result(first, 1, &[1], &[1])).unwrap();
        coordinator.finish_tail().unwrap();
        assert_eq!(coordinator.state(), "finalized");
        let next = FrameKey { execute_tick: 51, ..first };
        assert_eq!(
            coordinator.begin(next, ExecutionMode::RegionalSerial, [work(1, &[])]),
            Err(RuntimeError::WrongState),
        );
        // The finalized frame is still intact and is the only frame that can
        // be published; after publishing, exactly one new frame may begin.
        assert_eq!(coordinator.publish().unwrap().key, first);
        assert_eq!(coordinator.state(), "idle");
        coordinator.begin(next, ExecutionMode::RegionalSerial, [work(1, &[])]).unwrap();
    }
}
