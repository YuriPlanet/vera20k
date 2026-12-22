//! State that `c4_plant` owns.

use crate::sim::authority_tokens::NameNote;
use crate::sim::timer::CdTimer;

/// Shared per-building C4 / PostMortem detonation timer.
///
/// Native BuildingClass uses one latch and timer triple for both an infantry
/// C4 plant and a qualifying `CausesDelayKill` fatal hit. Once elapsed, the
/// building's own Update fires a forced C4Warhead receiver packet with damage
/// equal to its current HP.
///
/// IronCurtain/ForceShield entry cancels this state. Normal targets keep an
/// expired latch if the forced receiver unexpectedly leaves them alive;
/// BridgeRepairHut owns the separate consume-and-clear branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PendingC4Detonation {
    /// Native Building timer (`+0x528` start, `+0x530` duration), signed and
    /// unclamped; its remaining time drives the shorten test, the Building
    /// Update expiry and the checksum.
    timer: CdTimer,
    /// Retained source-object identity (`+0x540`). Fresh PostMortem arms leave
    /// this null; shortening an infantry C4 timer preserves its source.
    source_entity_id: Option<u64>,
}

impl PendingC4Detonation {
    /// A latch with `timer` and C4AppliedBy `source_entity_id`.
    pub fn new(timer: CdTimer, source_entity_id: Option<u64>) -> Self {
        Self {
            timer,
            source_entity_id,
        }
    }

    /// The fuse (`+0x528` start, `+0x530` duration).
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    /// C4AppliedBy (`+0x540`).
    pub fn source_entity_id(&self) -> Option<u64> {
        self.source_entity_id
    }
}

/// The building's C4/PostMortem latch: `None` until a C4 plant
/// ([`Self::plant`]) or a qualifying `CausesDelayKill` fatal hit
/// ([`Self::arm_post_mortem`]) arms it. IronCurtain/ForceShield entry and the
/// BridgeRepairHut's consume-and-clear branch drop it ([`Self::cancel`]); a
/// pointer expiry or a load that cannot resolve its source drops only the
/// source ([`Self::forget_source`]).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct C4Detonation {
    pending: Option<PendingC4Detonation>,
}

impl C4Detonation {
    /// The armed latch.
    pub fn pending(self) -> Option<PendingC4Detonation> {
        self.pending
    }

    /// The C4 arm's write (`0x0051A5A7..0x0051A608`): the fuse starts at
    /// `frame` with the planter as C4AppliedBy.
    pub fn plant(&mut self, frame: i32, fuse: i32, planter: u64, _: NameNote) {
        self.pending = Some(PendingC4Detonation::new(
            CdTimer::started(frame, fuse),
            Some(planter),
        ));
    }

    /// PostMortem's arm in `TechnoClass::ReceiveDamage`
    /// (`0x00701F0E..0x00701F5D`): a fresh latch, or a shorter fuse. It never
    /// writes C4AppliedBy, so a shortened plant keeps its planter.
    pub fn arm_post_mortem(&mut self, current_frame: i32, duration_frames: i32) {
        let replace = self
            .pending
            .is_none_or(|pending| duration_frames < pending.timer.remaining(current_frame));
        if replace {
            let retained_source = self.pending.and_then(|pending| pending.source_entity_id);
            self.pending = Some(PendingC4Detonation::new(
                CdTimer::started(current_frame, duration_frames),
                retained_source,
            ));
        }
    }

    /// DestructionEffects' write (`0x00441C43..0x00441C8C`): the fuse
    /// restarts at `frame` for `duration_frames`, 0 for an `Explodes=` type
    /// or a building dying while Selling, else 8. C4AppliedBy (`+0x540`) is
    /// kept for the survivors. The latch lives in the fuse here, so a building
    /// with no plant gains one; the Health 0 it dies at keeps the C4 expiry
    /// from firing it (`Simulation::tick_pending_building_detonation`).
    /// RESIDUAL: native writes only the fuse and leaves the latch (`+0x6DF`)
    /// clear. Trigger: a map trigger's sell order on an `Explodes=` or
    /// selling building in the frame it waits at Health 0. Effect: VERA's
    /// computer Sell_Back refuses it as C4-latched where native queues the
    /// sale; the building leaves at that Update either way. Frequency: a
    /// scripted sell landing in that one frame.
    pub fn arm_destruction(&mut self, frame: i32, duration_frames: i32) {
        self.restart_fuse(frame, duration_frames);
    }

    /// Ares `SpyEffect.SabotageDelay` (`BuildingExt::ExtData::InfiltratedBy
    /// @ 10012000`, hook `0x004571E0`): the latch (`+0x6DF`) is set and the
    /// fuse starts at `frame`; C4AppliedBy is left as it was.
    pub fn arm_sabotage(&mut self, frame: i32, duration_frames: i32) {
        self.restart_fuse(frame, duration_frames);
    }

    /// A latch whose fuse starts at `frame`, keeping C4AppliedBy.
    pub fn restart_fuse(&mut self, frame: i32, duration_frames: i32) {
        let retained_source = self.pending.and_then(|pending| pending.source_entity_id);
        self.pending = Some(PendingC4Detonation::new(
            CdTimer::started(frame, duration_frames),
            retained_source,
        ));
    }

    /// ReceiveDamage case 4's gate (`0x0044266B..0x00442690`): it UnInits a
    /// building, and runs AfterDestruction, only while the fuse has time left.
    pub fn has_time_left(self, frame: i32) -> bool {
        self.pending
            .is_some_and(|pending| pending.timer.remaining(frame) > 0)
    }

    /// `BuildingClass::IronCurtain @ 0x00457C90` (IronCurtain and ForceShield
    /// entry) and the BridgeRepairHut's expiry branch
    /// (`0x00440213..0x00440331`) drop the latch and C4AppliedBy.
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// `BuildingClass::PointerExpired @ 0x0044E8F0` nulls an expiring
    /// C4AppliedBy and keeps the fuse; a load whose source is gone does the
    /// same.
    pub fn forget_source(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.source_entity_id = None;
        }
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, pending: Option<PendingC4Detonation>) {
        NameNote::fixture();
        self.pending = pending;
    }
}
