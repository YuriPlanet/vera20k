//! Pure cross-region transaction state machine and session admission gate.
//!
//! Native receivers and native stores stay outside this module. The contract
//! records an immutable intent, validates it before any irreversible write,
//! consumes a prepared transaction exactly once for applying, validates the
//! actual workset receipt, and poisons the session when a fault occurs after
//! applying started. No rollback or whole-tick retry is offered.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::access::{AccessKey, AccessSet, AccessStamp, SessionId, WorkSet};
use crate::ownership::OwnershipEpoch;
use crate::ownership_atlas::OwnerAtlas;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxError {
    InvalidTxId,
    InvalidStamp,
    StampMismatch,
    ForeignSession,
    StaleEpoch,
    StaleVersion,
    UnknownObject,
    UnknownCell,
    StaleTx,
    DuplicateTx,
    Busy,
    NoActiveTx,
    InvalidTransition,
    WriteNotInReadSet,
    ExpectedNotRead,
    PreflightRejected,
    ApplyPanicked,
    ReceiverFault,
    ReceiptMismatch,
    MissingReceipt,
    UndeclaredRead,
    UndeclaredWrite,
    Poisoned,
    UnfinishedTransaction,
    StaleFrame,
    StaleView,
}

/// Complete native cause identity. Region ID and stable object ID are never
/// used as a substitute for this native execute/phase/visit/child order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxId {
    pub session: SessionId,
    pub epoch: OwnershipEpoch,
    pub execute_tick: u64,
    pub phase_ordinal: u16,
    pub visit_ordinal: u64,
    pub child_ordinal: u32,
    pub generation: u32,
}

impl TxId {
    pub const fn new(
        session: SessionId,
        epoch: OwnershipEpoch,
        execute_tick: u64,
        phase_ordinal: u16,
        visit_ordinal: u64,
        child_ordinal: u32,
        generation: u32,
    ) -> Self {
        Self {
            session,
            epoch,
            execute_tick,
            phase_ordinal,
            visit_ordinal,
            child_ordinal,
            generation,
        }
    }

    pub fn from_stamp(stamp: AccessStamp, visit_ordinal: u64, child_ordinal: u32) -> Self {
        Self {
            session: stamp.session,
            epoch: stamp.epoch,
            execute_tick: stamp.execute_tick,
            phase_ordinal: stamp.native_phase_ordinal,
            visit_ordinal,
            child_ordinal,
            generation: stamp.generation,
        }
    }

    pub fn validate(self) -> Result<(), TxError> {
        if self.session.0 == 0
            || self.epoch.0 == 0
            || self.execute_tick == 0
            || self.generation == 0
        {
            return Err(TxError::InvalidTxId);
        }
        Ok(())
    }

    fn progress(self) -> (u64, u16, u64, u32, u32) {
        (
            self.execute_tick,
            self.phase_ordinal,
            self.visit_ordinal,
            self.child_ordinal,
            self.generation,
        )
    }
}

// `OwnershipEpoch` intentionally has no `Ord` or `Hash` derives in ownership.rs,
// so the native cause identity derives these from the raw epoch value.
impl Ord for TxId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.session
            .cmp(&other.session)
            .then_with(|| self.epoch.0.cmp(&other.epoch.0))
            .then_with(|| self.execute_tick.cmp(&other.execute_tick))
            .then_with(|| self.phase_ordinal.cmp(&other.phase_ordinal))
            .then_with(|| self.visit_ordinal.cmp(&other.visit_ordinal))
            .then_with(|| self.child_ordinal.cmp(&other.child_ordinal))
            .then_with(|| self.generation.cmp(&other.generation))
    }
}

impl PartialOrd for TxId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for TxId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.session.hash(state);
        self.epoch.0.hash(state);
        self.execute_tick.hash(state);
        self.phase_ordinal.hash(state);
        self.visit_ordinal.hash(state);
        self.child_ordinal.hash(state);
        self.generation.hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxState {
    Intent,
    Prepared,
    Applying,
    Finalized,
    Poisoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReceiverKind(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TxOrder(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxFallback {
    Reject,
    Ordered,
    Merge,
}

/// Immutable transaction intent. Fields are private; arguments are opaque and
/// cannot be edited by a worker after admission. The expected atlas versions
/// are captured from the atlas at construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxIntent {
    id: TxId,
    stamp: AccessStamp,
    receiver: ReceiverKind,
    order: TxOrder,
    fallback: TxFallback,
    reads: AccessSet,
    writes: AccessSet,
    work: WorkSet,
    expected_versions: BTreeMap<AccessKey, u64>,
    expected_topology: u64,
    expected_layout: u64,
    expected_object_directory: u64,
    args: Vec<u8>,
}

impl TxIntent {
    pub fn new(
        atlas: &OwnerAtlas,
        id: TxId,
        stamp: AccessStamp,
        receiver: ReceiverKind,
        order: TxOrder,
        fallback: TxFallback,
        reads: AccessSet,
        writes: AccessSet,
        work: WorkSet,
        expected_versions: BTreeMap<AccessKey, u64>,
        args: Vec<u8>,
    ) -> Result<Self, TxError> {
        id.validate()?;
        stamp.validate().map_err(|_| TxError::InvalidStamp)?;
        if stamp.session != id.session
            || stamp.epoch != id.epoch
            || stamp.execute_tick != id.execute_tick
            || stamp.native_phase_ordinal != id.phase_ordinal
            || stamp.generation != id.generation
        {
            return Err(TxError::StampMismatch);
        }
        if atlas.epoch() != stamp.epoch {
            return Err(TxError::StaleEpoch);
        }
        if !writes.is_subset_of(&reads) {
            return Err(TxError::WriteNotInReadSet);
        }
        for key in expected_versions.keys() {
            if !reads.contains(key) {
                return Err(TxError::ExpectedNotRead);
            }
        }
        let versions = atlas.versions();
        Ok(Self {
            id,
            stamp,
            receiver,
            order,
            fallback,
            reads,
            writes,
            work,
            expected_versions,
            expected_topology: versions.topology(),
            expected_layout: versions.layout(),
            expected_object_directory: versions.object_directory(),
            args,
        })
    }

    pub fn id(&self) -> TxId { self.id }
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn receiver(&self) -> ReceiverKind { self.receiver }
    pub fn order(&self) -> TxOrder { self.order }
    pub fn fallback(&self) -> TxFallback { self.fallback }
    pub fn reads(&self) -> &AccessSet { &self.reads }
    pub fn writes(&self) -> &AccessSet { &self.writes }
    pub fn work(&self) -> &WorkSet { &self.work }
    pub fn expected_versions(&self) -> &BTreeMap<AccessKey, u64> { &self.expected_versions }
    pub fn expected_topology(&self) -> u64 { self.expected_topology }
    pub fn expected_layout(&self) -> u64 { self.expected_layout }
    pub fn expected_object_directory(&self) -> u64 { self.expected_object_directory }
    pub fn args(&self) -> &[u8] { &self.args }
}

/// Receipt reported by the actual native receiver. The workset must equal the
/// declared workset exactly; actual reads and writes must stay within the
/// declared sets, so undeclared accesses poison the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxReceipt {
    pub tx: TxId,
    pub stamp: AccessStamp,
    pub work: WorkSet,
    pub reads: AccessSet,
    pub writes: AccessSet,
}

impl TxReceipt {
    pub fn new(
        tx: TxId,
        stamp: AccessStamp,
        work: WorkSet,
        reads: AccessSet,
        writes: AccessSet,
    ) -> Self {
        Self { tx, stamp, work, reads, writes }
    }
}

/// Opaque record of a completed preflight reservation for the current phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxReservation {
    tx: TxId,
    stamp: AccessStamp,
    topology: u64,
    layout: u64,
    object_directory: u64,
}

impl TxReservation {
    pub fn tx(&self) -> TxId { self.tx }
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn topology(&self) -> u64 { self.topology }
    pub fn layout(&self) -> u64 { self.layout }
    pub fn object_directory(&self) -> u64 { self.object_directory }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommittedFrame {
    pub frame: u64,
    pub view: u64,
}

#[derive(Debug)]
struct ActiveTx {
    intent: TxIntent,
    state: TxState,
    reservation: Option<TxReservation>,
    receipt: Option<TxReceipt>,
    failure: Option<TxError>,
}

/// Session-level transaction coordinator. It enforces unique TxIds, monotonic
/// native order, one active transaction at a time, exact receipts and the
/// immutable committed frame gate. After any after-write fault the session is
/// poisoned and neither new work nor a new frame view can be published.
#[derive(Debug)]
pub struct TxCoordinator {
    session: SessionId,
    epoch: OwnershipEpoch,
    poisoned: bool,
    seen: BTreeSet<TxId>,
    last_progress: Option<(u64, u16, u64, u32, u32)>,
    active: Option<ActiveTx>,
    committed_frame: u64,
    committed_view: u64,
}

impl TxCoordinator {
    pub fn new(session: SessionId, epoch: OwnershipEpoch) -> Result<Self, TxError> {
        if session.0 == 0 || epoch.0 == 0 {
            return Err(TxError::InvalidTxId);
        }
        Ok(Self {
            session,
            epoch,
            poisoned: false,
            seen: BTreeSet::new(),
            last_progress: None,
            active: None,
            committed_frame: 0,
            committed_view: 0,
        })
    }

    pub fn poisoned(&self) -> bool { self.poisoned }
    pub fn active_state(&self) -> Option<TxState> {
        self.active.as_ref().map(|active| active.state)
    }
    pub fn active_tx(&self) -> Option<TxId> {
        self.active.as_ref().map(|active| active.intent.id())
    }
    pub fn reservation(&self) -> Option<&TxReservation> {
        self.active.as_ref().and_then(|active| active.reservation.as_ref())
    }
    pub fn receipt(&self) -> Option<&TxReceipt> {
        self.active.as_ref().and_then(|active| active.receipt.as_ref())
    }
    pub fn failure(&self) -> Option<TxError> {
        self.active.as_ref().and_then(|active| active.failure)
    }
    pub fn committed(&self) -> CommittedFrame {
        CommittedFrame { frame: self.committed_frame, view: self.committed_view }
    }

    /// Admit one immutable intent. The previous finalized transaction is
    /// replaced. Rejected admission does not consume the candidate.
    pub fn begin(&mut self, intent: TxIntent) -> Result<(), TxError> {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        if let Some(active) = &self.active {
            if active.state != TxState::Finalized {
                return Err(TxError::Busy);
            }
        }
        intent.id().validate()?;
        let stamp = intent.stamp();
        stamp.validate().map_err(|_| TxError::InvalidStamp)?;
        if intent.id().session != self.session || stamp.session != self.session {
            return Err(TxError::ForeignSession);
        }
        if intent.id().epoch != self.epoch || stamp.epoch != self.epoch {
            return Err(TxError::StaleEpoch);
        }
        if self.seen.contains(&intent.id()) {
            return Err(TxError::DuplicateTx);
        }
        let progress = intent.id().progress();
        if let Some(last) = self.last_progress {
            if progress <= last {
                return Err(TxError::StaleTx);
            }
        }
        self.seen.insert(intent.id());
        self.last_progress = Some(progress);
        self.active = Some(ActiveTx {
            intent,
            state: TxState::Intent,
            reservation: None,
            receipt: None,
            failure: None,
        });
        Ok(())
    }

    /// Complete read-only validation of the current intent against the atlas
    /// and the caller's native preflight. A refusal leaves the transaction in
    /// Intent with no reservation, so it can be aborted or replanned without
    /// poisoning the session or touching native state.
    pub fn prepare<F>(&mut self, atlas: &OwnerAtlas, check: F) -> Result<(), TxError>
    where
        F: FnOnce(&TxIntent) -> Result<(), TxError>,
    {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        let state = self.active.as_ref().ok_or(TxError::NoActiveTx)?.state;
        if state != TxState::Intent {
            return Err(TxError::InvalidTransition);
        }
        let validation = {
            let active = self.active.as_ref().ok_or(TxError::NoActiveTx)?;
            validate_intent_against_atlas(&active.intent, atlas)
        };
        if let Err(error) = validation {
            return Err(error);
        }
        let checked = {
            let active = self.active.as_ref().ok_or(TxError::NoActiveTx)?;
            check(&active.intent)
        };
        if let Err(error) = checked {
            return Err(error);
        }
        let active = self.active.as_mut().ok_or(TxError::NoActiveTx)?;
        if active.state != TxState::Intent {
            return Err(TxError::InvalidTransition);
        }
        let reservation = TxReservation {
            tx: active.intent.id(),
            stamp: active.intent.stamp(),
            topology: active.intent.expected_topology(),
            layout: active.intent.expected_layout(),
            object_directory: active.intent.expected_object_directory(),
        };
        active.reservation = Some(reservation);
        active.state = TxState::Prepared;
        Ok(())
    }

    /// Abort a pre-write transaction (Intent or Prepared). Seen TxIds are
    /// never retired, so any replan must use a new native identity.
    pub fn abort_before_write(&mut self) -> Result<(), TxError> {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        let state = self.active.as_ref().ok_or(TxError::NoActiveTx)?.state;
        match state {
            TxState::Intent | TxState::Prepared => {
                self.active = None;
                Ok(())
            }
            _ => Err(TxError::InvalidTransition),
        }
    }

    /// Consume the one-shot Prepared state, run the native receiver, and
    /// validate its receipt. Any error, undeclared access or panic after this
    /// transition poisons the whole session; the previous committed view stays
    /// immutable and no retry is possible.
    pub fn apply<F>(&mut self, run: F) -> Result<(), TxError>
    where
        F: FnOnce(&TxIntent) -> Result<TxReceipt, TxError>,
    {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        {
            let active = self.active.as_mut().ok_or(TxError::NoActiveTx)?;
            if active.state != TxState::Prepared || active.reservation.is_none() {
                return Err(TxError::InvalidTransition);
            }
            active.state = TxState::Applying;
        }
        let outcome = {
            let active = self.active.as_ref().ok_or(TxError::NoActiveTx)?;
            let intent = &active.intent;
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(intent))) {
                Ok(result) => result,
                Err(_) => Err(TxError::ApplyPanicked),
            }
        };
        let receipt = match outcome {
            Ok(receipt) => receipt,
            Err(error) => {
                self.poison_active(error);
                return Err(error);
            }
        };
        let checked = {
            let active = self.active.as_ref().ok_or(TxError::NoActiveTx)?;
            check_receipt(&active.intent, &receipt)
        };
        if let Err(error) = checked {
            self.poison_active(error);
            return Err(error);
        }
        let active = self.active.as_mut().ok_or(TxError::NoActiveTx)?;
        active.receipt = Some(receipt);
        Ok(())
    }

    /// Apply-time preflight against the live atlas. A stale reservation or
    /// expected resource version refuses before the native callback runs and
    /// leaves the transaction Prepared and abortable (no write, no poison).
    /// Production native callers must use this form rather than `apply`.
    pub fn apply_checked<F>(&mut self, atlas: &OwnerAtlas, run: F) -> Result<(), TxError>
    where
        F: FnOnce(&TxIntent) -> Result<TxReceipt, TxError>,
    {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        self.validate_reservation_against_atlas(atlas)?;
        self.apply(run)
    }

    fn validate_reservation_against_atlas(&self, atlas: &OwnerAtlas) -> Result<(), TxError> {
        let active = self.active.as_ref().ok_or(TxError::NoActiveTx)?;
        let reservation = active.reservation.as_ref().ok_or(TxError::InvalidTransition)?;
        if atlas.epoch() != self.epoch || reservation.stamp.epoch != self.epoch {
            return Err(TxError::StaleEpoch);
        }
        let versions = atlas.versions();
        if versions.topology() != reservation.topology
            || versions.layout() != reservation.layout
            || versions.object_directory() != reservation.object_directory
        {
            return Err(TxError::StaleVersion);
        }
        validate_intent_against_atlas(&active.intent, atlas)?;
        for (key, expected) in active.intent.expected_versions() {
            let current = match key {
                AccessKey::Object(object) => {
                    atlas.object_version(*object).ok_or(TxError::StaleVersion)?
                }
                AccessKey::Footprint(footprint) => {
                    atlas.object_version(footprint.object).ok_or(TxError::StaleVersion)?
                }
                AccessKey::Cell(cell) => {
                    let chunk = atlas.layout().chunk_of_cell(*cell)
                        .map_err(|_| TxError::UnknownCell)?;
                    atlas.tile_version(chunk).ok_or(TxError::StaleVersion)?
                }
                _ => continue,
            };
            if current != *expected {
                return Err(TxError::StaleVersion);
            }
        }
        Ok(())
    }

    /// Finalize an Applying transaction exactly once and return its receipt.
    pub fn finalize(&mut self) -> Result<TxReceipt, TxError> {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        let state = self.active.as_ref().ok_or(TxError::NoActiveTx)?.state;
        if state != TxState::Applying {
            return Err(TxError::InvalidTransition);
        }
        let receipt = match self.active.as_ref().and_then(|active| active.receipt.clone()) {
            Some(receipt) => receipt,
            None => {
                self.poison_active(TxError::MissingReceipt);
                return Err(TxError::MissingReceipt);
            }
        };
        if let Some(active) = self.active.as_mut() {
            active.state = TxState::Finalized;
            active.reservation = None;
        }
        Ok(receipt)
    }

    /// Publish a new immutable committed frame view. Publication is refused
    /// while a transaction is incomplete or after the session is poisoned.
    pub fn publish_frame(&mut self, frame: u64, view: u64) -> Result<CommittedFrame, TxError> {
        if self.poisoned {
            return Err(TxError::Poisoned);
        }
        if let Some(active) = &self.active {
            if active.state != TxState::Finalized {
                return Err(TxError::UnfinishedTransaction);
            }
        }
        if frame <= self.committed_frame {
            return Err(TxError::StaleFrame);
        }
        if view <= self.committed_view {
            return Err(TxError::StaleView);
        }
        self.committed_frame = frame;
        self.committed_view = view;
        Ok(CommittedFrame { frame, view })
    }

    /// Explicit fatal stop from the native adapter after an after-write fault.
    pub fn poison(&mut self, error: TxError) {
        self.poison_active(error);
    }

    fn poison_active(&mut self, error: TxError) {
        self.poisoned = true;
        if let Some(active) = self.active.as_mut() {
            active.state = TxState::Poisoned;
            active.reservation = None;
            active.receipt = None;
            active.failure = Some(error);
        }
    }
}

fn validate_atlas_key(atlas: &OwnerAtlas, key: AccessKey) -> Result<(), TxError> {
    match key {
        AccessKey::Object(object) => {
            atlas.resolve_object(object).map_err(|_| TxError::UnknownObject)?;
        }
        AccessKey::Cell(cell) => {
            atlas.owner_of_cell(cell).map_err(|_| TxError::UnknownCell)?;
        }
        AccessKey::Footprint(footprint) => {
            atlas.resolve_object(footprint.object).map_err(|_| TxError::UnknownObject)?;
        }
        AccessKey::Manager(_)
        | AccessKey::Reservation(_)
        | AccessKey::AirBucket(_)
        | AccessKey::TrackBucket(_)
        | AccessKey::Global(_) => {}
    }
    Ok(())
}

fn validate_intent_against_atlas(intent: &TxIntent, atlas: &OwnerAtlas) -> Result<(), TxError> {
    if atlas.epoch() != intent.stamp().epoch {
        return Err(TxError::StaleEpoch);
    }
    let versions = atlas.versions();
    if versions.topology() != intent.expected_topology()
        || versions.layout() != intent.expected_layout()
        || versions.object_directory() != intent.expected_object_directory()
    {
        return Err(TxError::StaleVersion);
    }
    for key in intent.reads().iter() {
        validate_atlas_key(atlas, key)?;
    }
    for key in intent.writes().iter() {
        validate_atlas_key(atlas, key)?;
    }
    for work in intent.work().iter() {
        atlas.resolve_object(work.object).map_err(|_| TxError::UnknownObject)?;
    }
    for (key, expected) in intent.expected_versions() {
        match *key {
            AccessKey::Object(object) => {
                let version = atlas.object_version(object).ok_or(TxError::StaleVersion)?;
                if version != *expected {
                    return Err(TxError::StaleVersion);
                }
            }
            AccessKey::Footprint(footprint) => {
                let version = atlas.object_version(footprint.object).ok_or(TxError::StaleVersion)?;
                if version != *expected {
                    return Err(TxError::StaleVersion);
                }
            }
            AccessKey::Cell(cell) => {
                let chunk = atlas
                    .layout()
                    .chunk_of_cell(cell)
                    .map_err(|_| TxError::UnknownCell)?;
                let version = atlas.tile_version(chunk).ok_or(TxError::StaleVersion)?;
                if version != *expected {
                    return Err(TxError::StaleVersion);
                }
            }
            AccessKey::Manager(_)
            | AccessKey::Reservation(_)
            | AccessKey::AirBucket(_)
            | AccessKey::TrackBucket(_)
            | AccessKey::Global(_) => {}
        }
    }
    Ok(())
}

fn check_receipt(intent: &TxIntent, receipt: &TxReceipt) -> Result<(), TxError> {
    if receipt.tx != intent.id() || receipt.stamp != intent.stamp() {
        return Err(TxError::ReceiptMismatch);
    }
    if &receipt.work != intent.work() {
        return Err(TxError::ReceiptMismatch);
    }
    if !receipt.reads.is_subset_of(intent.reads()) {
        return Err(TxError::UndeclaredRead);
    }
    if !receipt.writes.is_subset_of(intent.writes()) {
        return Err(TxError::UndeclaredWrite);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use crate::access::{WorkKey, WorkStage};
    use crate::ownership::RegionId;
    use crate::ownership_atlas::{CellKey, ChunkKey, ObjectKey, ObjectOwner, TileLayout};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NativeState {
        hp: i32,
        funds: i64,
        history: Vec<&'static str>,
        spawned: u32,
    }

    fn setup() -> (OwnerAtlas, RegionId, ObjectKey, AccessStamp, SessionId) {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let layout = TileLayout::new(19, 13, 8).unwrap();
        let mut atlas = OwnerAtlas::new(
            OwnershipEpoch(6),
            layout,
            [r0, r1],
            [
                (ChunkKey::new(0, 0), r0),
                (ChunkKey::new(1, 0), r0),
                (ChunkKey::new(2, 0), r0),
                (ChunkKey::new(0, 1), r0),
                (ChunkKey::new(1, 1), r0),
                (ChunkKey::new(2, 1), r1),
            ],
        )
        .unwrap();
        let fence = atlas.quiescent_fence(1);
        let object = atlas.spawn_object(fence, ObjectOwner::Region(r0)).unwrap();
        let session = SessionId(11);
        let stamp = AccessStamp::new(session, 1, 0, 0, atlas.epoch(), 1, 1);
        (atlas, r0, object, stamp, session)
    }

    fn intent_for(
        atlas: &OwnerAtlas,
        stamp: AccessStamp,
        visit: u64,
        child: u32,
        object: ObjectKey,
        work: &WorkSet,
        expected: BTreeMap<AccessKey, u64>,
    ) -> TxIntent {
        let key = AccessKey::Object(object);
        let reads = AccessSet::from_keys([key]);
        let writes = AccessSet::from_keys([key]);
        let id = TxId::from_stamp(stamp, visit, child);
        TxIntent::new(
            atlas,
            id,
            stamp,
            ReceiverKind(1),
            TxOrder(visit),
            TxFallback::Reject,
            reads,
            writes,
            work.clone(),
            expected,
            b"damage".to_vec(),
        )
        .unwrap()
    }

    #[test]
    fn spatial_tx_preflight_refusal_preserves_native_state() {
        let (atlas, _r0, obj, stamp, session) = setup();
        let cell = CellKey::new(0, 0);
        let key_obj = AccessKey::Object(obj);
        let key_cell = AccessKey::Cell(cell);
        let reads = AccessSet::from_keys([key_obj, key_cell]);
        let writes = AccessSet::from_keys([key_cell]);
        let mut work = WorkSet::new();
        work.insert(WorkKey::new(1, obj, WorkStage(3), 0)).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert(key_obj, atlas.object_version(obj).unwrap());
        expected.insert(key_cell, atlas.tile_version(ChunkKey::new(0, 0)).unwrap());
        let id = TxId::from_stamp(stamp, 1, 0);
        let intent = TxIntent::new(
            &atlas,
            id,
            stamp,
            ReceiverKind(1),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"damage".to_vec(),
        )
        .unwrap();
        assert_eq!(intent.args().len(), 6);
        assert_eq!(intent.expected_versions(), &expected);
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        coordinator.begin(intent).unwrap();
        let mut native =
            NativeState { hp: 10, funds: 100, history: Vec::new(), spawned: 0 };
        let before = native.clone();
        let refused = coordinator.prepare(&atlas, |_intent| -> Result<(), TxError> {
            if native.funds < 5 {
                return Err(TxError::PreflightRejected);
            }
            Err(TxError::PreflightRejected)
        });
        assert_eq!(refused, Err(TxError::PreflightRejected));
        assert_eq!(coordinator.active_state(), Some(TxState::Intent));
        assert!(coordinator.reservation().is_none());
        assert!(!coordinator.poisoned());
        assert_eq!(coordinator.committed(), CommittedFrame { frame: 0, view: 0 });
        assert_eq!(native, before);
        coordinator.abort_before_write().unwrap();
        assert_eq!(coordinator.active_state(), None);
        // Ordered replan uses a new native visit identity.
        let id2 = TxId::from_stamp(stamp, 2, 0);
        let ordered = TxIntent::new(
            &atlas,
            id2,
            stamp,
            ReceiverKind(1),
            TxOrder(2),
            TxFallback::Ordered,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"damage".to_vec(),
        )
        .unwrap();
        coordinator.begin(ordered).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        assert_eq!(coordinator.active_state(), Some(TxState::Prepared));
        assert!(coordinator.reservation().is_some());
        assert_eq!(
            coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }),
            Err(TxError::InvalidTransition)
        );
        coordinator
            .apply(|intent| -> Result<TxReceipt, TxError> {
                native.hp -= 3;
                native.funds -= 5;
                native.history.push("damage");
                native.spawned += 1;
                Ok(TxReceipt::new(
                    intent.id(),
                    intent.stamp(),
                    intent.work().clone(),
                    intent.reads().clone(),
                    intent.writes().clone(),
                ))
            })
            .unwrap();
        assert_eq!(coordinator.active_state(), Some(TxState::Applying));
        let receipt = coordinator.finalize().unwrap();
        assert_eq!(receipt.tx, id2);
        assert_eq!(coordinator.active_state(), Some(TxState::Finalized));
        assert_eq!(coordinator.publish_frame(1, 1), Ok(CommittedFrame { frame: 1, view: 1 }));
        assert_eq!(
            native,
            NativeState { hp: 7, funds: 95, history: vec!["damage"], spawned: 1 }
        );
        assert_eq!(coordinator.committed(), CommittedFrame { frame: 1, view: 1 });
    }

    #[test]
    fn spatial_tx_apply_checked_refuses_stale_atlas_before_native_callback() {
        use std::cell::Cell;
        let (mut atlas, _r0, obj, stamp, session) = setup();
        let key = AccessKey::Object(obj);
        let mut work = WorkSet::new();
        work.insert(WorkKey::new(1, obj, WorkStage(5), 0)).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert(key, atlas.object_version(obj).unwrap());
        let intent = intent_for(&atlas, stamp, 1, 0, obj, &work, expected);
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        // Atlas changes after prepare: the old intent must not reach the
        // real native callback or write anything.
        atlas
            .transition_object(atlas.version_fence(), obj, ObjectOwner::Global)
            .unwrap();
        let called = Cell::new(false);
        let result = coordinator.apply_checked(&atlas, |intent| -> Result<TxReceipt, TxError> {
            called.set(true);
            Ok(TxReceipt::new(
                intent.id(),
                intent.stamp(),
                intent.work().clone(),
                intent.reads().clone(),
                intent.writes().clone(),
            ))
        });
        assert_eq!(result, Err(TxError::StaleVersion));
        assert!(!called.get(), "stale native callback executed");
        assert_eq!(coordinator.active_state(), Some(TxState::Prepared));
        assert!(!coordinator.poisoned());
        coordinator.abort_before_write().unwrap();
        assert_eq!(coordinator.active_state(), None);
    }

    #[test]
    fn spatial_tx_write_failure_poison_no_frame_view() {
        let (atlas, _r0, obj, stamp, session) = setup();
        let key_obj = AccessKey::Object(obj);
        let reads = AccessSet::from_keys([key_obj]);
        let writes = AccessSet::from_keys([key_obj]);
        let mut work = WorkSet::new();
        work.insert(WorkKey::new(1, obj, WorkStage(4), 0)).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert(key_obj, atlas.object_version(obj).unwrap());
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        assert_eq!(coordinator.publish_frame(1, 1), Ok(CommittedFrame { frame: 1, view: 1 }));
        let id = TxId::from_stamp(stamp, 1, 0);
        let intent = TxIntent::new(
            &atlas,
            id,
            stamp,
            ReceiverKind(2),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"fire".to_vec(),
        )
        .unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        let mut history = Vec::<&'static str>::new();
        let result = coordinator.apply(|_intent| -> Result<TxReceipt, TxError> {
            history.push("partial-hit");
            Err(TxError::ReceiverFault)
        });
        assert_eq!(result, Err(TxError::ReceiverFault));
        assert!(coordinator.poisoned());
        assert_eq!(coordinator.active_state(), Some(TxState::Poisoned));
        assert!(coordinator.receipt().is_none());
        assert!(coordinator.reservation().is_none());
        assert_eq!(coordinator.failure(), Some(TxError::ReceiverFault));
        assert_eq!(history, vec!["partial-hit"]);
        assert_eq!(coordinator.committed(), CommittedFrame { frame: 1, view: 1 });
        assert_eq!(coordinator.publish_frame(2, 2), Err(TxError::Poisoned));
        assert_eq!(coordinator.committed(), CommittedFrame { frame: 1, view: 1 });
        assert_eq!(coordinator.finalize(), Err(TxError::Poisoned));
        assert_eq!(coordinator.abort_before_write(), Err(TxError::Poisoned));
        let next_id = TxId::from_stamp(stamp, 2, 0);
        let next = TxIntent::new(
            &atlas,
            next_id,
            stamp,
            ReceiverKind(2),
            TxOrder(2),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"fire".to_vec(),
        )
        .unwrap();
        assert_eq!(coordinator.begin(next), Err(TxError::Poisoned));
        assert_eq!(
            coordinator.apply(|intent| -> Result<TxReceipt, TxError> {
                Ok(TxReceipt::new(
                    intent.id(),
                    intent.stamp(),
                    intent.work().clone(),
                    intent.reads().clone(),
                    intent.writes().clone(),
                ))
            }),
            Err(TxError::Poisoned)
        );
        // A panic after Applying is caught and poisons exactly like an error.
        let (atlas2, _r0, obj2, stamp2, session2) = setup();
        let mut coordinator2 = TxCoordinator::new(session2, atlas2.epoch()).unwrap();
        let key_obj2 = AccessKey::Object(obj2);
        let mut work2 = WorkSet::new();
        work2.insert(WorkKey::new(1, obj2, WorkStage(5), 0)).unwrap();
        let mut expected2 = BTreeMap::new();
        expected2.insert(key_obj2, atlas2.object_version(obj2).unwrap());
        let intent2 = TxIntent::new(
            &atlas2,
            TxId::from_stamp(stamp2, 1, 0),
            stamp2,
            ReceiverKind(2),
            TxOrder(1),
            TxFallback::Reject,
            AccessSet::from_keys([key_obj2]),
            AccessSet::from_keys([key_obj2]),
            work2,
            expected2,
            b"panic".to_vec(),
        )
        .unwrap();
        coordinator2.begin(intent2).unwrap();
        coordinator2.prepare(&atlas2, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        let panicked: Result<(), TxError> = coordinator2.apply(|_| -> Result<TxReceipt, TxError> {
            panic!("after-write panic");
        });
        assert_eq!(panicked, Err(TxError::ApplyPanicked));
        assert!(coordinator2.poisoned());
        assert_eq!(coordinator2.active_state(), Some(TxState::Poisoned));
        assert!(coordinator2.receipt().is_none());
        assert_eq!(coordinator2.publish_frame(1, 1), Err(TxError::Poisoned));
        assert_eq!(coordinator2.committed(), CommittedFrame { frame: 0, view: 0 });
    }

    #[test]
    fn spatial_tx_rejects_duplicate_stale_and_unprepared_work() {
        let (mut atlas, _r0, obj, stamp, session) = setup();
        let key_obj = AccessKey::Object(obj);
        let mut work = WorkSet::new();
        work.insert(WorkKey::new(1, obj, WorkStage(6), 0)).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert(key_obj, atlas.object_version(obj).unwrap());
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        let intent1 = intent_for(&atlas, stamp, 1, 0, obj, &work, expected.clone());
        coordinator.begin(intent1).unwrap();
        assert_eq!(
            coordinator.apply(|intent| -> Result<TxReceipt, TxError> {
                Ok(TxReceipt::new(
                    intent.id(),
                    intent.stamp(),
                    intent.work().clone(),
                    intent.reads().clone(),
                    intent.writes().clone(),
                ))
            }),
            Err(TxError::InvalidTransition)
        );
        assert_eq!(coordinator.active_state(), Some(TxState::Intent));
        assert!(!coordinator.poisoned());
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        assert_eq!(
            coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }),
            Err(TxError::InvalidTransition)
        );
        coordinator.abort_before_write().unwrap();
        assert_eq!(coordinator.active_state(), None);
        let replay = intent_for(&atlas, stamp, 1, 0, obj, &work, expected.clone());
        assert_eq!(coordinator.begin(replay), Err(TxError::DuplicateTx));
        let older = intent_for(&atlas, stamp, 0, 0, obj, &work, expected.clone());
        assert_eq!(coordinator.begin(older), Err(TxError::StaleTx));
        // A stale atlas layout is refused before any write and preserves Intent.
        let intent2 = intent_for(&atlas, stamp, 2, 0, obj, &work, expected.clone());
        coordinator.begin(intent2).unwrap();
        let fence = atlas.quiescent_fence(2);
        atlas.retire_layout(fence).unwrap();
        assert_eq!(coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }), Err(TxError::StaleVersion));
        assert_eq!(coordinator.active_state(), Some(TxState::Intent));
        assert!(coordinator.reservation().is_none());
        assert!(!coordinator.poisoned());
        coordinator.abort_before_write().unwrap();
        // A stale object generation is rejected, never silently repaired.
        let old_key = ObjectKey::new(obj.id, obj.generation);
        let fence = atlas.quiescent_fence(3);
        let moved = atlas.transition_object(fence, old_key, ObjectOwner::Global).unwrap();
        assert_eq!(moved, ObjectKey::new(obj.id, obj.generation + 1));
        let stale_intent = intent_for(&atlas, stamp, 3, 0, old_key, &work, BTreeMap::new());
        coordinator.begin(stale_intent).unwrap();
        assert_eq!(coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }), Err(TxError::UnknownObject));
        assert_eq!(coordinator.active_state(), Some(TxState::Intent));
        assert!(!coordinator.poisoned());
        coordinator.abort_before_write().unwrap();
        assert_eq!(
            coordinator.begin(intent_for(&atlas, stamp, 0, 0, moved, &work, BTreeMap::new())),
            Err(TxError::StaleTx)
        );
    }

    #[test]
    fn spatial_tx_receipt_requires_exact_workset_and_declared_writes() {
        let (atlas, _r0, obj, stamp, session) = setup();
        let key_obj = AccessKey::Object(obj);
        let reads = AccessSet::from_keys([key_obj]);
        let writes = AccessSet::from_keys([key_obj]);
        let mut work = WorkSet::new();
        work.insert(WorkKey::new(1, obj, WorkStage(7), 0)).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert(key_obj, atlas.object_version(obj).unwrap());
        // Intent construction rejects undeclared writes and unread versions.
        let bad_writes = AccessSet::from_keys([AccessKey::Cell(CellKey::new(0, 0))]);
        let bad_id = TxId::from_stamp(stamp, 1, 0);
        assert_eq!(
            TxIntent::new(
                &atlas,
                bad_id,
                stamp,
                ReceiverKind(4),
                TxOrder(1),
                TxFallback::Reject,
                reads.clone(),
                bad_writes,
                work.clone(),
                BTreeMap::new(),
                Vec::new(),
            )
            .err(),
            Some(TxError::WriteNotInReadSet)
        );
        let mut unread_expected = BTreeMap::new();
        unread_expected.insert(AccessKey::Cell(CellKey::new(0, 0)), 1);
        assert_eq!(
            TxIntent::new(
                &atlas,
                bad_id,
                stamp,
                ReceiverKind(4),
                TxOrder(1),
                TxFallback::Reject,
                reads.clone(),
                writes.clone(),
                work.clone(),
                unread_expected,
                Vec::new(),
            )
            .err(),
            Some(TxError::ExpectedNotRead)
        );
        // Missing workset entry in the receipt poisons.
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        let intent = TxIntent::new(
            &atlas,
            TxId::from_stamp(stamp, 1, 0),
            stamp,
            ReceiverKind(4),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"one".to_vec(),
        )
        .unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        let result = coordinator.apply(|intent| -> Result<TxReceipt, TxError> {
            Ok(TxReceipt::new(
                intent.id(),
                intent.stamp(),
                WorkSet::new(),
                intent.reads().clone(),
                intent.writes().clone(),
            ))
        });
        assert_eq!(result, Err(TxError::ReceiptMismatch));
        assert!(coordinator.poisoned());
        assert_eq!(coordinator.active_state(), Some(TxState::Poisoned));
        assert!(coordinator.receipt().is_none());
        assert_eq!(coordinator.publish_frame(1, 1), Err(TxError::Poisoned));
        // Undeclared write poisons.
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        let intent = TxIntent::new(
            &atlas,
            TxId::from_stamp(stamp, 1, 0),
            stamp,
            ReceiverKind(4),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"two".to_vec(),
        )
        .unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        let extra_write = AccessKey::Cell(CellKey::new(0, 0));
        let result = coordinator.apply(|intent| -> Result<TxReceipt, TxError> {
            let mut actual_writes = intent.writes().clone();
            actual_writes.insert(extra_write);
            Ok(TxReceipt::new(
                intent.id(),
                intent.stamp(),
                intent.work().clone(),
                intent.reads().clone(),
                actual_writes,
            ))
        });
        assert_eq!(result, Err(TxError::UndeclaredWrite));
        assert!(coordinator.poisoned());
        assert!(coordinator.receipt().is_none());
        // Undeclared read poisons too.
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        let intent = TxIntent::new(
            &atlas,
            TxId::from_stamp(stamp, 1, 0),
            stamp,
            ReceiverKind(4),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"three".to_vec(),
        )
        .unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        let result = coordinator.apply(|intent| -> Result<TxReceipt, TxError> {
            let mut actual_reads = intent.reads().clone();
            actual_reads.insert(extra_write);
            Ok(TxReceipt::new(
                intent.id(),
                intent.stamp(),
                intent.work().clone(),
                actual_reads,
                intent.writes().clone(),
            ))
        });
        assert_eq!(result, Err(TxError::UndeclaredRead));
        assert!(coordinator.poisoned());
        // Exact receipt finalizes once and permits monotonic frame publication.
        let mut coordinator = TxCoordinator::new(session, atlas.epoch()).unwrap();
        let intent = TxIntent::new(
            &atlas,
            TxId::from_stamp(stamp, 1, 0),
            stamp,
            ReceiverKind(4),
            TxOrder(1),
            TxFallback::Reject,
            reads.clone(),
            writes.clone(),
            work.clone(),
            expected.clone(),
            b"four".to_vec(),
        )
        .unwrap();
        coordinator.begin(intent).unwrap();
        coordinator.prepare(&atlas, |_| -> Result<(), TxError> { Ok(()) }).unwrap();
        coordinator
            .apply(|intent| -> Result<TxReceipt, TxError> {
                Ok(TxReceipt::new(
                    intent.id(),
                    intent.stamp(),
                    intent.work().clone(),
                    intent.reads().clone(),
                    intent.writes().clone(),
                ))
            })
            .unwrap();
        assert_eq!(coordinator.active_state(), Some(TxState::Applying));
        let receipt = coordinator.finalize().unwrap();
        assert_eq!(receipt.work.len(), 1);
        assert_eq!(coordinator.active_state(), Some(TxState::Finalized));
        assert_eq!(coordinator.finalize(), Err(TxError::InvalidTransition));
        assert_eq!(coordinator.publish_frame(1, 1), Ok(CommittedFrame { frame: 1, view: 1 }));
        assert_eq!(coordinator.publish_frame(1, 2), Err(TxError::StaleFrame));
        assert_eq!(coordinator.publish_frame(2, 1), Err(TxError::StaleView));
        assert_eq!(coordinator.publish_frame(2, 2), Ok(CommittedFrame { frame: 2, view: 2 }));
    }
}
