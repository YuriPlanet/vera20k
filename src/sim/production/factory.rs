//! Per-(house, category) factories and their deterministic registry: the
//! authoritative production state.
//!
//! This module owns production charging and the queue-of-record: a build
//! starts owing its house's Cost_Of without a money check, `step_all` steps
//! each build once per rate and charges `balance/steps_left` per step, a
//! shortfall rewinds the step onto on-hold, a user hold sets suspension across
//! rate refreshes until same-type Resume, and an abandoned build reports the Balance
//! it still owed for the lifecycle owner's refund. State here is serialized
//! and folded into the lockstep hash.
//!
//! Determinism: `BTreeMap<(InternedId, ProductionCategory), Factory>` (both key
//! components derive `Ord`) gives sorted iteration for replay/lockstep; no
//! `HashMap`, no fixed-size player array, no `1<<idx` bitmask — satisfies the
//! 30-player scale target. No RNG. Charges are integer math; `time_to_build`
//! reproduces gamemd's x87 arithmetic through `util::native_x87`.
//!
//! Depends on: `sim/intern`, `sim/production/production_types` (ProductionCategory,
//! BuildQueueState), `sim/economy` (the house wallet), `rules` (type cost and
//! build-time factors), and `sim/world::Simulation` (read-only) for the inputs.
//! NEVER on render/ui/audio/net (sim invariant #1).

mod state;
pub use state::ProductionState;

use std::collections::{BTreeMap, VecDeque};
use std::hash::{Hash, Hasher};

use crate::rules::object_type::{BuildCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::production::live_rules::LiveProductionRules;
pub use crate::sim::production::production_types::PRODUCTION_STEPS;
use crate::sim::production::production_types::ProductionCategory;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

/// Per-step frame-rate clamp (the engine clamps `total/54` into `[1, 255]`).
pub const STEP_RATE_MIN: u16 = 1;
pub const STEP_RATE_MAX: u16 = 255;

/// The object a factory holds from start through delivery. Active-retail
/// `FactoryClass::StartProduction @ 0x004C9C70` calls the type's create-instance
/// virtual immediately and stores that constructed Techno at `Factory+0x58`.
/// Therefore every live active build has one limbo `entity_id` from production
/// start; completion, delivery retries, and cancellation operate on that same
/// identity rather than constructing at completion.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "SavedPendingObject", into = "SavedPendingObject")]
pub struct PendingObject {
    pub type_id: InternedId,
    pub entity_id: Option<u64>,
    /// Local completion notification belongs to the held object, not to each
    /// delivery attempt. A refused Unlimbo keeps this serialized latch; the next
    /// promoted object starts clear. Delivered score/history has its own owner.
    pub completion_accounted: bool,
    /// The commander places only products it ordered. A module uses the
    /// same house queue and may claim or release production mid-build.
    pub commander_order: bool,
}

/// Older saves stored the completion bool in one byte. Its low bit keeps
/// that meaning. The next bit records who will deliver this product.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedPendingObject {
    type_id: InternedId,
    entity_id: Option<u64>,
    delivery_flags: u8,
}

impl From<PendingObject> for SavedPendingObject {
    fn from(object: PendingObject) -> Self {
        Self {
            type_id: object.type_id,
            entity_id: object.entity_id,
            delivery_flags: u8::from(object.completion_accounted)
                | (u8::from(object.commander_order) << 1),
        }
    }
}

impl TryFrom<SavedPendingObject> for PendingObject {
    type Error = &'static str;

    fn try_from(saved: SavedPendingObject) -> Result<Self, Self::Error> {
        if saved.delivery_flags > 3 {
            return Err("invalid factory product delivery flags");
        }
        Ok(Self {
            type_id: saved.type_id,
            entity_id: saved.entity_id,
            completion_accounted: saved.delivery_flags & 1 != 0,
            commander_order: saved.delivery_flags & 2 != 0,
        })
    }
}

/// One queued (not-yet-active) build waiting behind the active object — the
/// queue-of-record element: the type and its enqueue stamp. State, progress and
/// balance belong only to the active build (the `Factory` head fields).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueEntry {
    pub type_id: InternedId,
    /// The monotonic temporal stamp minted at enqueue (`next_enqueue_order`).
    pub enqueue_order: u64,
}

/// One authoritative production state machine per (house, category), owned by
/// `FactoryRegistry`. The factory retains its unpaid obligation; Economy owns cash.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Factory {
    owner: InternedId,
    category: ProductionCategory,
    /// `0..=54`; completion at `PRODUCTION_STEPS`.
    progress: u16,
    /// Frames per step, `clamp(Time_To_Build / 54, 1, 255)` (Factory `+0x38`);
    /// `0` before the build starts and after Suspend/completion, until the
    /// House's rate-only reassessment may rewrite it independently of +70.
    step_rate_frames: u16,
    /// The step timer (Factory `+0x2C`), anchored to the native frame: a step
    /// comes once `step_rate_frames` frames have passed since the last one.
    step_timer: CdTimer,
    /// Remaining cost still owed (Factory `+0x60`), charged down per step:
    /// StartProduction seeds it with the type's Cost_Of for the owner
    /// (`0x004C9DE1..0x004C9DEA`).
    balance: i32,
    /// Factory `+0x58`. `FactoryClass::SetObject @ 0x004C9E10` has no caller
    /// or data reference in gamemd (only YRpp names it), so nothing outside
    /// StartProduction stores a held object and it has no port.
    object: Option<PendingObject>,
    /// The last step could not be afforded (Factory `+0x5C`); the step was
    /// rewound and the next one retries at the same rate.
    on_hold: bool,
    /// Factory `+0x70`, shared by Suspend4C9E60 and completion4C9C06.
    /// The rate-only House power pass4CA6E0 preserves this authority even
    /// when it restores a nonzero rate on a user-held or completed factory.
    /// Native evidence: tools/sidebar_oracle/factory_hold_resume.md.
    suspended: bool,
    /// Factory+71: blocks House50927C's automatic recovery while +70 is set.
    /// Constructor4C98F7 and affordable Resume4C9F6C set it; accepted
    /// Suspend4C9E71 writes its argument. It is not a second pause flag.
    /// Only this owner mutates it; save/hash retain the distinction.
    auto_resume_blocked: bool,
    /// FIFO queue-of-record waiting behind the active object (Factory `+0x40`).
    queue: VecDeque<QueueEntry>,
    /// The factory's construction order: gamemd appends each new FactoryClass
    /// to the global Factories vector (ctor `0x004C9974..0x004C9989`), and
    /// `LogicClass` runs `FactoryClass::AI` in that order (`0x0055B66A..`).
    /// Set from the build's enqueue stamp when the factory is created. A
    /// promotion or NULL-product rearm keeps this identity and charge order:
    /// original Begin4FA350 reuses the live Factory after PointerExpired.
    /// Source: cameo_order.md, same-category rearm history.
    insertion_seq: u64,
    /// Factory+5D. StartProduction/Abandon/CompletedProduction and an actual
    /// stage advance set this; StripAI consumes it through4C9C60, even when
    /// the object is unfinished. Completion accounting and +71 are separate.
    /// Native: basic-factory-output-event-admission-research (active gamemd).
    #[serde(default)]
    changed: bool,
}

impl Default for Factory {
    fn default() -> Self {
        Self {
            owner: Default::default(),
            category: Default::default(),
            progress: 0,
            step_rate_frames: 0,
            step_timer: Default::default(),
            balance: 0,
            object: None,
            on_hold: false,
            suspended: false,
            auto_resume_blocked: true,
            queue: Default::default(),
            insertion_seq: 0,
            changed: false,
        }
    }
}

impl Factory {
    /// The owning house (Factory `+0x6C`).
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn category(&self) -> ProductionCategory {
        self.category
    }

    pub fn progress(&self) -> u16 {
        self.progress
    }

    pub fn step_rate_frames(&self) -> u16 {
        self.step_rate_frames
    }

    pub fn step_timer(&self) -> &CdTimer {
        &self.step_timer
    }

    pub fn balance(&self) -> i32 {
        self.balance
    }

    pub fn object(&self) -> Option<&PendingObject> {
        self.object.as_ref()
    }

    /// `FactoryClass::IsWaitingForFunds @ 0x004C9C50` (+5C), read by
    /// StripAI6A8F99 to stop the cameo's predicted clock.
    pub fn on_hold(&self) -> bool {
        self.on_hold
    }

    pub fn suspended(&self) -> bool {
        self.suspended
    }

    pub fn queue(&self) -> &VecDeque<QueueEntry> {
        &self.queue
    }

    pub fn insertion_seq(&self) -> u64 {
        self.insertion_seq
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_for_test(&mut self, value: InternedId) {
        self.owner = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_category_for_test(&mut self, value: ProductionCategory) {
        self.category = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_for_test(&mut self, value: Option<PendingObject>) {
        self.object = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_balance_for_test(&mut self, value: i32) {
        self.balance = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_hold_for_test(&mut self, value: bool) {
        self.on_hold = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_progress_for_test(&mut self, value: u16) {
        self.progress = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_rate_frames_for_test(&mut self, value: u16) {
        self.step_rate_frames = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_timer_for_test(&mut self, value: CdTimer) {
        self.step_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_suspended_for_test(&mut self, value: bool) {
        self.suspended = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn object_mut_for_test(&mut self) -> &mut Option<PendingObject> {
        &mut self.object
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn changed_for_test(&self) -> bool {
        self.changed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn auto_resume_blocked_for_test(&self) -> bool {
        self.auto_resume_blocked
    }

    /// The world chooses registry holder order;
    /// this owner folds shared Factory state. Strip HasChanged4C9C60 and its
    /// completion notification are process-local, just like current_house;
    /// visiting different local sidebars must not change a shared state hash.
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        self.owner.hash(hasher);
        (self.category as u8).hash(hasher);
        self.insertion_seq.hash(hasher);
        self.progress.hash(hasher);
        self.step_rate_frames.hash(hasher);
        self.step_timer.start_frame().hash(hasher);
        self.step_timer.duration().hash(hasher);
        self.balance.hash(hasher);
        match &self.object {
            Some(object) => {
                1u8.hash(hasher);
                object.type_id.hash(hasher);
                if object.commander_order {
                    b"commander-order".hash(hasher);
                }
                match object.entity_id {
                    Some(entity) => {
                        1u8.hash(hasher);
                        entity.hash(hasher);
                    }
                    None => 0u8.hash(hasher),
                }
            }
            None => 0u8.hash(hasher),
        }
        self.on_hold.hash(hasher);
        self.suspended.hash(hasher);
        self.auto_resume_blocked.hash(hasher);
        (self.queue.len() as u64).hash(hasher);
        for entry in &self.queue {
            entry.type_id.hash(hasher);
            entry.enqueue_order.hash(hasher);
        }
    }

    /// One read-only projection for House and Building holders. All queue,
    /// sidebar and input consumers share FactoryView's native running test.
    pub fn view(&self) -> FactoryView<'_> {
        FactoryView {
            construction_order: self.insertion_seq,
            step_rate_frames: self.step_rate_frames,
            progress: self.progress,
            on_hold: self.on_hold,
            suspended: self.suspended,
            object: self.object.as_ref(),
            queue: &self.queue,
        }
    }

    /// The step rate for a build of `time_to_build` frames: `clamp(total / 54,
    /// 1, 255)`, the division truncating. The build start
    /// `FactoryClass::ResumeProduction @ 0x004C9EA0`
    /// computes it at `0x004C9EEF..0x004C9F28`; the house power pass
    /// (`0x004CA6E0`, from `0x00508D88`) rewrites only this rate.
    fn set_rate(&mut self, time_to_build: i32) {
        self.step_rate_frames = build_step_rate(time_to_build);
    }

    /// FactoryResume4C9EA0 for represented Techno-held builds. Admission
    /// precedes every write. An admitted resume clears +70 and restarts its
    /// interval BEFORE checking AvailableMoney. A short wallet returns false
    /// with those effects and the previous +71 intact. Only affordability
    /// sets +71 and permits the held-start re-suspension4C9F74..4C9F99.
    /// Special non-Techno Factory+68 products are not represented here.
    fn resume(
        &mut self,
        time_to_build: i32,
        frame: u32,
        held_start: bool,
        available_money: i32,
    ) -> bool {
        if self.object.is_none() || !self.suspended || self.progress == PRODUCTION_STEPS {
            return false;
        }
        self.suspended = false;
        self.set_rate(time_to_build);
        self.step_timer = CdTimer::started(frame as i32, i32::from(self.step_rate_frames));
        // The represented held-Techno guard above excludes stage54;
        // native4C9F3E..4C9F4D divides by the current remaining stages.
        let charge = self.balance / (i32::from(PRODUCTION_STEPS) - i32::from(self.progress));
        if available_money < charge {
            return false;
        }
        self.auto_resume_blocked = true;
        if held_start {
            self.suspend(true, frame);
        }
        true
    }

    /// `FactoryClass::Suspend @ 0x004C9E60`: refused when
    /// the factory is already stopped (`+0x70`, which completion sets too);
    /// otherwise the rate clears and the step timer restarts empty at `frame`.
    /// The progress, balance and a cash stall are kept.
    fn suspend(&mut self, user: bool, frame: u32) -> bool {
        if self.suspended {
            return false;
        }
        self.auto_resume_blocked = user;
        self.suspended = true;
        self.step_rate_frames = 0;
        self.step_timer = CdTimer::started(frame as i32, 0);
        true
    }

    /// Compute the per-step credit charge for the next tentative step if this
    /// factory is armed, unsuspended, and below final stage.
    pub(crate) fn next_step_charge(&self) -> Option<i32> {
        if self.object.is_none() || self.suspended || self.progress >= PRODUCTION_STEPS {
            return None;
        }
        let next_progress = self.progress + 1;
        let steps_left = PRODUCTION_STEPS - next_progress;
        let charge = if steps_left == 0 {
            self.balance
        } else {
            self.balance / i32::from(steps_left)
        };
        Some(charge)
    }

    /// Compute the per-step charge if this factory is eligible and its cadence
    /// timer has expired at `frame`. Does not mutate timer or progress so a
    /// vanished house skips cleanly.
    pub(crate) fn due_cadence_charge(&self, frame: u32) -> Option<i32> {
        if self.step_rate_frames == 0 || !self.step_timer.expired(frame as i32) {
            return None;
        }
        self.next_step_charge()
    }

    /// Commit or rewind one tentative step whose precomputed charge was
    /// evaluated by the house credit owner.
    pub(crate) fn apply_step_result(&mut self, charge: i32, paid: bool) -> StepOutcome {
        if self.object.is_none() || self.suspended || self.progress >= PRODUCTION_STEPS {
            return StepOutcome::Idle;
        }
        self.changed = true;
        if !paid {
            self.on_hold = true;
            return StepOutcome::Stalled;
        }
        self.progress += 1;
        self.on_hold = false;
        self.balance -= charge;
        if self.progress >= PRODUCTION_STEPS {
            debug_assert_eq!(
                self.balance, 0,
                "the steps_left==1 step must have zeroed the balance"
            );
            self.balance = 0;
            self.suspended = true;
            return StepOutcome::Completed;
        }
        StepOutcome::Stepped
    }

    /// Advance one step against a test credit wallet (compatibility helper for
    /// existing save/restore tests that drive a single factory step directly).
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_one_step(&mut self, wallet: &mut impl CreditWalletTest) -> StepOutcome {
        if self.on_hold {
            return StepOutcome::Idle;
        }
        let Some(charge) = self.next_step_charge() else {
            return StepOutcome::Idle;
        };
        let paid = if wallet.available_money() >= charge {
            wallet.spend_money(charge);
            true
        } else {
            false
        };
        self.apply_step_result(charge, paid)
    }

    /// `FactoryClass::AbandonProduction @ 0x004C9FF0`: the active object goes
    /// whether or not it is finished (`0x004CA0FC`) and the factory is left
    /// idle with its queue intact. Its refund, `Cost_Of(owner) - Balance` at
    /// cancel time (`0x004CA037..0x004CA046`), needs the owner's live cost, so
    /// the returned object carries the Balance for the lifecycle owner to
    /// credit. `None` without an active object.
    fn pending_abandonment(&self) -> Option<AbandonedObject> {
        let object = self.object.as_ref()?;
        Some(AbandonedObject {
            type_id: object.type_id,
            balance: self.balance,
            entity_id: object.entity_id,
        })
    }

    ///4CA053..4CA07E follows the refund. Keep held identity visible through
    /// the destructor; PointerExpired/4CA0FF clears it afterward. Native+71
    /// automatic-recovery latch+71 and cash-stall+5C are untouched.
    /// NULL held performs no reset.
    fn abandon_production(&mut self, frame: u32) -> Option<AbandonedObject> {
        let abandoned = self.pending_abandonment()?;
        self.balance = 0;
        self.step_rate_frames = 0;
        self.step_timer.start(frame as i32, 0);
        self.progress = 0;
        self.suspended = true;
        self.changed = true;
        Some(abandoned)
    }

    /// Queue-pop kernel of StartNextQueued4CA5A0. The caller must pass the
    /// popped type through HouseBeginProduction(force=1) before constructing
    /// anything (4CA60A). Rejection consumes the entry without a new object,
    /// timer, balance, identity or RNG draw. StartNext never deletes Factory.
    pub fn start_next_queued(&mut self) -> Option<InternedId> {
        if self.object.is_some() || (self.step_rate_frames != 0 && !self.suspended) {
            return None;
        }
        self.queue.pop_front().map(|entry| entry.type_id)
    }
}

/// Test-only wallet adapter for single-step factory tests. Production frame
/// stepping uses [`super::scheduler::ProductionFrameSweep`] with concrete
/// house credit borrows instead.
#[cfg(any(test, feature = "test-support"))]
pub trait CreditWalletTest {
    fn available_money(&self) -> i32;
    fn spend_money(&mut self, amount: i32);
}

/// Narrow world lookup adapter so `FactoryView::build_step_rate(sim, rules)`
/// keeps compiling for app sidebar code without coupling `vera20k-sim-production`
/// to `Simulation`.
pub trait HeldBuildDuration {
    fn held_time_to_build(&self, rules: &RuleSet, held: &PendingObject) -> i32;
}

/// The inputs `TechnoClass::Time_To_Build @ 0x006F47A0` reads, as the native
/// fields hold them. The caller resolves them for the object under
/// construction; the port is a pure function of these values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeToBuildInputs {
    /// The type's `Cost=` (TechnoType `+0x610`).
    pub cost: i32,
    /// `[General] BuildSpeed=` (Rules `+0x1748`).
    pub build_speed: NativeF64Bits,
    /// The owner's country `BuildTime*Mult=` for the type's class
    /// (`HouseClass @ 0x0050C0A0`).
    pub country_multiplier: NativeF32Bits,
    /// The type's `BuildTimeMultiplier=` (TechnoType `+0x608`).
    pub build_time_multiplier: NativeF32Bits,
    /// The owner's power output and drain (House `+0x53A4`, `+0x53A8`).
    pub power_output: i32,
    pub power_drain: i32,
    /// `[General] LowPowerPenaltyModifier=`, `MinLowPowerProductionSpeed=` and
    /// `MaxLowPowerProductionSpeed=` (Rules `+0x578`, `+0x570`, `+0x574`).
    pub low_power_penalty: NativeF32Bits,
    pub min_low_power_speed: NativeF32Bits,
    pub max_low_power_speed: NativeF32Bits,
    /// The owner's factory count for the object's class (`0x00500910`).
    pub factory_count: i32,
    /// `[General] MultipleFactory=` (Rules `+0x57C`).
    pub multiple_factory: NativeF32Bits,
    /// A wall building (BuildingType `+0x1571`), and
    /// `[General] WallBuildSpeedCoefficient=` (Rules `+0x758`).
    pub wall: bool,
    pub wall_coefficient: NativeF64Bits,
}

/// `0.9` at `0x007F4E80`: 900 frames per minute at 15 fps over 1000 credits,
/// so `BuildSpeed=` is the minutes a 1000-credit object takes.
const BUILD_TIME_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3FEC_CCCC_CCCC_CCCD);
/// `0.01f` at `0x007F4E34`: the low-power speed when it would be zero.
const LOW_POWER_SPEED_FLOOR: NativeF32Bits = NativeF32Bits::from_bits(0x3C23_D70A);

/// `TechnoTypeClass::Time_To_Build @ 0x00711EE0`, virtual +0x88:
/// Cost x BuildSpeed x 0.9, truncated under the process's 53-bit chop
/// control word. Both the real Techno duration and Select6AB8A3's initial
/// sidebar prediction call this type-level kernel.
/// Native executable controls: tools/sidebar_oracle/pending_production.json.
pub fn type_base_build_time(cost: i32, build_speed: NativeF64Bits) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;

    X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_i32(cost), X87::load_f64(build_speed)),
        X87::load_f64(BUILD_TIME_SCALE),
    ))
}

/// Ares `TechnoTypeClass_GetBuildSpeed` (`10041D40`, hook `0x00711EE0`):
/// `BuildTime.Speed` (else `[General] BuildSpeed=`) times `BuildTime.Cost`
/// (else `Cost=`), over 1000.0 (`1009E580`), times 900.0 (`10095ED0`),
/// truncated by ftol `100772B0` under the process's 53-bit chop word.
pub fn ares_type_build_time(cost: i32, build_speed: NativeF64Bits) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;

    X87::ftol_i32_low_masked(X87::mul(
        X87::div(
            X87::mul(X87::load_f64(build_speed), X87::load_i32(cost)),
            X87::load_f64(NativeF64Bits::from_bits(0x408F_4000_0000_0000)),
        ),
        X87::load_f64(NativeF64Bits::from_bits(0x408C_2000_0000_0000)),
    ))
}

/// TechnoType vt+0x88 for `obj`: [`type_base_build_time`], or when Ares plays
/// [`ares_type_build_time`] over its `BuildTime.Cost`/`BuildTime.Speed`.
/// `live` holds the `BuildSpeed=` in force (`live_rules`).
pub fn type_build_time(obj: &ObjectType, rules: &RuleSet, live: &LiveProductionRules) -> i32 {
    let build_speed = live.build_speed(rules);
    if rules.ares_form() {
        let ext = obj.ares_production();
        ares_type_build_time(
            ext.build_time_cost().unwrap_or(obj.cost),
            ext.build_time_speed().unwrap_or(build_speed),
        )
    } else {
        type_base_build_time(obj.cost, build_speed)
    }
}

/// A factory category's bit in a Wasm module's factory-kind mask (Building,
/// Defense, Infantry, Vehicle, Naval, Aircraft).
pub const fn factory_kind_bit(category: ProductionCategory) -> u8 {
    1 << match category {
        ProductionCategory::Building => 0,
        ProductionCategory::Defense => 1,
        ProductionCategory::Infantry => 2,
        ProductionCategory::Vehicle => 3,
        ProductionCategory::Ship => 4,
        ProductionCategory::Aircraft => 5,
    }
}

/// Every factory kind bit set for instant production across all lines.
pub const ALL_FACTORY_KINDS: u8 = 0b11_1111;

/// Convert total build time in frames into the clamped frames-per-step rate.
pub fn build_step_rate(time_to_build: i32) -> u16 {
    let per_step = time_to_build / i32::from(PRODUCTION_STEPS);
    per_step.clamp(i32::from(STEP_RATE_MIN), i32::from(STEP_RATE_MAX)) as u16
}

/// `TechnoClass::Time_To_Build @ 0x006F47A0`: the frames an object takes to
/// build, before the build start (`0x004C9EA0`) divides it into 54 steps. Each stage
/// truncates (`_ftol`) under the process's 53-bit chop control word.
pub fn time_to_build(inputs: &TimeToBuildInputs) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering as Order};

    // TechnoType vt+0x88 (`0x00711EE0`): Cost x BuildSpeed x 0.9.
    let base = type_base_build_time(inputs.cost, inputs.build_speed);
    // `0x006F47CE..0x006F47D7`: the country multiplier times that (FIMUL).
    let mut time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.country_multiplier),
        X87::load_i32(base),
    ));
    // `0x006F47E4..0x006F47F4`: the type's BuildTimeMultiplier.
    time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(time),
        X87::load_f32(inputs.build_time_multiplier),
    ));
    // `0x006F4803..0x006F4886`: divide by the low-power speed. The power ratio
    // is spilled as a float (`0x006F4808`).
    let ratio = X87::load_f32(X87::store_f32_masked_chop(
        crate::sim::sim_geo::native_power_ratio(inputs.power_output, inputs.power_drain),
    ));
    let one = X87::load_f32(NativeF32Bits::ONE);
    let mut speed = X87::sub(
        one,
        X87::mul(
            X87::sub(one, ratio),
            X87::load_f32(inputs.low_power_penalty),
        ),
    );
    let min_speed = X87::load_f32(inputs.min_low_power_speed);
    if X87::compare(speed, min_speed) != Order::Greater {
        speed = min_speed;
    }
    // The upper clamp applies only below full power (`0x006F4841..0x006F4869`).
    if matches!(X87::compare(ratio, one), Order::Less | Order::Unordered) {
        let max_speed = X87::load_f32(inputs.max_low_power_speed);
        if !matches!(
            X87::compare(speed, max_speed),
            Order::Less | Order::Unordered
        ) {
            speed = max_speed;
        }
    }
    if matches!(
        X87::compare(speed, X87::load_f32(NativeF32Bits::POSITIVE_ZERO)),
        Order::Equal | Order::Unordered
    ) {
        speed = X87::load_f32(LOW_POWER_SPEED_FLOOR);
    }
    time = X87::ftol_i32_low_masked(X87::div(X87::load_i32(time), speed));
    // `0x006F48E1..0x006F4916`: once more per extra factory, when the
    // multiplier is positive.
    let multiple_factory = X87::load_f32(inputs.multiple_factory);
    if X87::compare(
        multiple_factory,
        X87::load_f32(NativeF32Bits::POSITIVE_ZERO),
    ) == Order::Greater
    {
        for _ in 0..inputs.factory_count.wrapping_sub(1).max(0) {
            time = X87::ftol_i32_low_masked(X87::mul(X87::load_i32(time), multiple_factory));
        }
    }
    // `0x006F4917..0x006F4943`: a wall building's coefficient comes last.
    if inputs.wall {
        time = X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(time),
            X87::load_f64(inputs.wall_coefficient),
        ));
    }
    time
}

/// Ares `TechnoClass_GetBuildTime` (`10041AB0`, hook `0x006F47A0`, resuming
/// at `0x006F4955`), which replaces [`time_to_build`]'s body:
/// - the base is [`ares_type_build_time`], times the country multiplier
///   (`0x0050C0A0`), then the type's BuildTimeMultiplier times the time
///   stored as a float (`10041B46..10041B4E`);
/// - the power ratio (`0x004FCE30`) stays binary64 (no float spill);
///   `BuildTime.LowPowerPenalty`, `.MinLowPower` and `.MaxLowPower` replace
///   the `[General]` floats; any speed below 0.01 (`1009E578`, binary64)
///   becomes 0.01, not only zero;
/// - `BuildTime.MultipleFactory` replaces `MultipleFactory=`;
/// - the wall coefficient applies only while `BuildTime.Speed` is unset,
///   which `inputs.wall` already holds ([`ObjectType::wall_build_speed_applies`]).
pub fn ares_time_to_build(
    inputs: &TimeToBuildInputs,
    ext: &crate::rules::ares_production::ProductionTypeRules,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering as Order};

    let base = ares_type_build_time(
        ext.build_time_cost().unwrap_or(inputs.cost),
        ext.build_time_speed().unwrap_or(inputs.build_speed),
    );
    let mut time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.country_multiplier),
        X87::load_i32(base),
    ));
    time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.build_time_multiplier),
        X87::load_f32(X87::store_f32_masked_chop(X87::load_i32(time))),
    ));
    let power = crate::sim::sim_geo::native_power_ratio(inputs.power_output, inputs.power_drain);
    let read = |value: Option<NativeF64Bits>, general: NativeF32Bits| {
        value.map_or_else(|| X87::load_f32(general), X87::load_f64)
    };
    let penalty = read(ext.build_time_low_power_penalty(), inputs.low_power_penalty);
    let min_speed = read(ext.build_time_min_low_power(), inputs.min_low_power_speed);
    let max_speed = read(ext.build_time_max_low_power(), inputs.max_low_power_speed);
    let one = X87::load_f64(NativeF64Bits::ONE);
    let mut speed = X87::sub(one, X87::mul(X87::sub(one, power), penalty));
    // 10041BC1..10041BDB: `fcomi` + `jbe`, so only a strict excess clamps.
    if X87::compare(min_speed, speed) == Order::Greater {
        speed = min_speed;
    }
    if X87::compare(one, power) == Order::Greater
        && X87::compare(speed, max_speed) == Order::Greater
    {
        speed = max_speed;
    }
    let floor = X87::load_f64(NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B));
    if X87::compare(floor, speed) == Order::Greater {
        speed = floor;
    }
    time = X87::ftol_i32_low_masked(X87::div(X87::load_i32(time), speed));
    let multiple_factory = read(ext.build_time_multiple_factory(), inputs.multiple_factory);
    if X87::compare(
        multiple_factory,
        X87::load_f64(NativeF64Bits::POSITIVE_ZERO),
    ) == Order::Greater
    {
        for _ in 0..inputs.factory_count.wrapping_sub(1).max(0) {
            time = X87::ftol_i32_low_masked(X87::mul(X87::load_i32(time), multiple_factory));
        }
    }
    if inputs.wall {
        time = X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(time),
            X87::load_f64(inputs.wall_coefficient),
        ));
    }
    time
}

/// Outcome of a single factory step (consumer is the P3 charge stepper + the
/// conservation assert). Derives are serde-free (the no-hash contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Idle,
    Stepped,
    Stalled,
    Completed,
}

/// The object `FactoryClass::AbandonProduction @ 0x004C9FF0` let go: its type,
/// the Balance still unpaid and its limbo identity, which the Simulation owner
/// destroys without rewinding RNG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbandonedObject {
    pub type_id: InternedId,
    pub balance: i32,
    pub entity_id: Option<u64>,
}

/// StartProduction stores the Cost_Of as the Balance unclamped
/// (`0x004C9DEA`) and on the object (`+0x300`, `0x004C9DED`).
///
/// RESIDUAL: VERA seeds a negative Cost_Of as 0, since its step charge and
/// wallet assume a non-negative Balance. Trigger: a type whose Cost_Of is
/// negative; no retail type has one. Effect: such a build is free instead of
/// paying the house, and its cancel refund (Cost_Of less that Balance) takes
/// the Cost_Of instead of nothing.
///
fn seeded_balance(cost: i32) -> i32 {
    cost.max(0)
}

/// Outcome of a `FactoryEdit::cancel_one`. Serde-free — the same no-hash
/// discipline as `StepOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)] // NO serde
pub enum CancelOutcome {
    /// No factory for (owner, category), or the type matched neither a queued
    /// copy nor the active object. A true no-op.
    NoMatch,
    /// Queued copies of `type_id` were removed and the active object kept. No
    /// refund — a queued item was never charged.
    QueuedRemoved,
    /// Wildcard -1 or nonzero Building BuildCat admitted NULL-held cleanup.
    /// No object exists to refund; HouseAbandon's later queue test decides
    /// StartNext versus Factory deletion.
    AdmittedEmpty,
    /// The active object was admitted for abandonment; the lifecycle owner
    /// credits its refund and destroys it (`FactoryClass::AbandonProduction @ 0x004C9FF0`
    /// deletes the object stored at `Factory+0x58`).
    AbandonedActive(AbandonedObject),
}

/// Outcome of a House production admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueOutcome {
    /// A new active object was armed; its Techno still has to be constructed.
    Started,
    /// The build joined the queue behind the active object.
    Queued,
    /// The append was refused: the queue already holds `[General]
    /// MaximumQueuedObjects=` builds (`FactoryClass::StartProduction
    /// 0x004C9CD8..0x004C9CDE`), or the house is at the type's build limit
    /// (`0x004C9CEA`).
    AppendRefused,
}

/// Borrow-only read view of one factory, for the lifecycle and delivery code and
/// tests. Never mutates or owns state; suspension covers user hold and completion.
/// Queue, sidebar and input share its native rate/+70/IsComplete decision.
pub struct FactoryView<'a> {
    construction_order: u64,
    step_rate_frames: u16,
    pub progress: u16,
    pub on_hold: bool,
    pub suspended: bool,
    pub object: Option<&'a PendingObject>,
    pub queue: &'a VecDeque<QueueEntry>,
}

impl<'a> FactoryView<'a> {
    pub fn construction_order(&self) -> u64 {
        self.construction_order
    }

    /// The frames each of the 54 steps takes now: the rate the build start
    /// and the house power pass write ([`Factory::step_rate_frames`]).
    pub fn step_rate_frames(&self) -> u16 {
        self.step_rate_frames
    }

    /// Recompute the held product's current step rate from live world rules.
    pub fn build_step_rate(&self, ctx: &impl HeldBuildDuration, rules: &RuleSet) -> u16 {
        let duration = self
            .object
            .map_or(0, |held| ctx.held_time_to_build(rules, held));
        build_step_rate(duration)
    }

    /// Select6AAE01/6AAE0D and6AB2A9/6AB2B5, plus Draw6A9E9C/6A9EB0,
    /// read rate and suspension
    /// independently of IsComplete. A cash stall retains a running rate.
    pub fn is_running(&self) -> bool {
        self.step_rate_frames != 0 && !self.suspended
    }

    /// Select6AAE01/6AB2A9 reads the linked Factory, independently of the
    /// currently held object's type. Stopped Left then calls IsComplete at
    ///6AB2BD; stopped Right abandons without that query.
    pub fn cameo_state(&self) -> super::BuildQueueState {
        if self.is_running() {
            super::BuildQueueState::Building
        } else if self.complete_object().is_some() {
            super::BuildQueueState::Done
        } else {
            super::BuildQueueState::Paused
        }
    }

    /// `FactoryClass::IsComplete @ 0x004CA130`: the held object once it has
    /// reached exactly the last stage (`0x36`, CMP4CA13C).
    /// Rate and suspension are caller guards, not part of IsComplete.
    /// Its special-item arm (`+0x68`) is
    /// dormant: FactoryClass's own writers store only -1 there (`0x004C990D`,
    /// `0x004CA058`, `0x004CA1F0`), so `FactoryClass::GetSpecialItem @
    /// 0x004CA170`, read by Select6AB2D9 only after IsComplete with no held
    /// object, is never reached and has no port.
    pub fn complete_object(&self) -> Option<&'a PendingObject> {
        self.object.filter(|_| self.progress == PRODUCTION_STEPS)
    }
}

/// Who holds a factory. gamemd keeps every FactoryClass in one vector,
/// stepped in construction order, and points at each from one holder: the
/// House's slot for the category, which a player's production fills
/// (`HouseClass::Begin_Production @ 0x004FA350`), or the building that
/// produces for a computer house (`BuildingClass+0x524`, filled by
/// `BuildingClass::Factory_AI @ 0x004500F0`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum FactoryHolder {
    House(InternedId, ProductionCategory),
    Building(u64),
    /// Experimental `PerFactoryQueues=yes`: one independent player queue per
    /// `(building_id, category)`. Construction Yards naturally hold both
    /// `(cy_id, Building)` and `(cy_id, Defense)` (YR / C&C 3 dual-queue).
    PlayerBuilding(u64, ProductionCategory),
}

/// Deterministic registry of all factories, keyed by their holder rather
/// than gamemd's global factory array, so it needs no fixed-size player array.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedFactoryRegistry")]
pub struct FactoryRegistry {
    factories: BTreeMap<FactoryHolder, Factory>,
    /// The frame sweep indexes factories in construction order, breaking ties
    /// by holder. A sorted vector keeps the cursor cheap between registry edits.
    /// Only insertion and removal update this index. Loading rebuilds it from
    /// the map, so both saves and state hashes omit it.
    #[serde(skip)]
    construction_order: Vec<(u64, FactoryHolder)>,
}

/// A saved [`FactoryRegistry`]: its factories, from which a load rebuilds the
/// construction-order index.
#[derive(serde::Deserialize)]
#[serde(rename = "FactoryRegistry")]
struct SavedFactoryRegistry {
    factories: BTreeMap<FactoryHolder, Factory>,
}

impl From<SavedFactoryRegistry> for FactoryRegistry {
    fn from(saved: SavedFactoryRegistry) -> Self {
        let mut construction_order: Vec<_> = saved
            .factories
            .iter()
            .map(|(&holder, factory)| (factory.insertion_seq, holder))
            .collect();
        construction_order.sort_unstable();
        Self {
            factories: saved.factories,
            construction_order,
        }
    }
}

/// An edit of existing factories cannot replace the registry or create a
/// factory with a caller-supplied construction order.
pub struct FactoryEdit<'a> {
    registry: &'a mut FactoryRegistry,
}

impl FactoryRegistry {
    pub fn edit(&mut self) -> FactoryEdit<'_> {
        FactoryEdit { registry: self }
    }

    /// Register `factory` under `holder`, in its construction order. A
    /// factory it replaces leaves the order with it.
    fn insert(&mut self, holder: FactoryHolder, factory: Factory) {
        let key = (factory.insertion_seq, holder);
        if let Some(replaced) = self.factories.insert(holder, factory) {
            self.remove_order_entry((replaced.insertion_seq, holder));
        }
        // New factories append. Transferring a slot keeps its original stamp.
        let index = self
            .construction_order
            .partition_point(|entry| *entry < key);
        self.construction_order.insert(index, key);
    }

    fn remove(&mut self, holder: FactoryHolder) -> Option<Factory> {
        let factory = self.factories.remove(&holder)?;
        self.remove_order_entry((factory.insertion_seq, holder));
        Some(factory)
    }

    fn remove_order_entry(&mut self, key: (u64, FactoryHolder)) {
        let index = self
            .construction_order
            .binary_search(&key)
            .expect("each registered factory has one construction-order entry");
        self.construction_order.remove(index);
    }

    /// The frame sweep changes progress and timers but never registry membership.
    /// Its cursor can therefore read the stored order without copying it.
    pub(super) fn factory_in_order(&self, index: usize) -> Option<(FactoryHolder, &Factory)> {
        let &(_, holder) = self.construction_order.get(index)?;
        Some((holder, self.factories.get(&holder)?))
    }

    /// Supply a specific construction order to attachment and placement fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_building_factory_for_test(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        order: u64,
        cost: i32,
    ) {
        self.create_building_factory(building, owner, category, type_id, order, cost);
    }

    /// Saved keys participate in factory identity; restoration must validate
    /// them against the embedded values before accepting world relationships.
    pub fn keyed_factories(&self) -> impl Iterator<Item = (&FactoryHolder, &Factory)> {
        self.factories.iter()
    }

    /// Seed the queue kernel without constructing a world object. External
    /// fixtures explicitly finish construction when their scenario requires it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_enqueue_kernel(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        enqueue_order: u64,
        cost: i32,
    ) -> bool {
        self.enqueue_at(
            FactoryHolder::House(owner, category),
            owner,
            category,
            type_id,
            enqueue_order,
            cost,
            i32::MAX,
            false,
            false,
        ) == EnqueueOutcome::Started
    }

    /// Read-only sidebar projection. Never mutates.
    pub fn view(&self, owner: InternedId, category: ProductionCategory) -> Option<FactoryView<'_>> {
        self.factories
            .get(&FactoryHolder::House(owner, category))
            .map(Factory::view)
    }

    /// Read-only projection for one independent player-building queue slot.
    pub fn player_building_view(
        &self,
        building_id: u64,
        category: ProductionCategory,
    ) -> Option<FactoryView<'_>> {
        self.factories
            .get(&FactoryHolder::PlayerBuilding(building_id, category))
            .map(Factory::view)
    }

    /// Every independent player-building factory owned by `owner` for
    /// `category`, in construction order.
    pub fn player_building_factories(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> impl Iterator<Item = (u64, &Factory)> {
        self.holders_insertion_ordered()
            .filter_map(move |(holder, factory)| match holder {
                FactoryHolder::PlayerBuilding(building_id, cat)
                    if factory.owner() == owner && cat == category =>
                {
                    Some((building_id, factory))
                }
                _ => None,
            })
    }

    /// The factory producing `category` for `owner`: its House slot (a
    /// player's production), else its first independent player-building slot,
    /// else the first factory a building of that owner holds for the category
    /// in construction order (a computer house's, `BuildingClass+0x524`).
    pub fn owner_view(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<FactoryView<'_>> {
        self.view(owner, category)
            .or_else(|| {
                self.player_building_factories(owner, category)
                    .next()
                    .map(|(_, factory)| factory.view())
            })
            .or_else(|| {
                self.holders_insertion_ordered()
                    .find(|(holder, factory)| {
                        matches!(holder, FactoryHolder::Building(_))
                            && factory.owner() == owner
                            && factory.category() == category
                    })
                    .map(|(_, factory)| factory.view())
            })
    }

    /// FactoryClass::PointerExpired4CA580, called by Dispatch725957 for
    /// either expiry control: only a matching held product (+58) is cleared.
    /// The factory, queue, stage, balance, rates and timers remain intact.
    /// Source: cameo_order.md current/saved product-expiry histories.
    /// Answers whether any factory held `entity_id`.
    fn pointer_expired(&mut self, entity_id: u64) -> bool {
        let mut held = false;
        for factory in self.factories.values_mut() {
            if factory
                .object
                .as_ref()
                .is_some_and(|object| object.entity_id == Some(entity_id))
            {
                held = true;
                factory.object = None;
            }
        }
        held
    }

    /// `FactoryClass::CountTotal @ 0x004CA670` on `owner`'s factory for
    /// `category`: one for its object if that is `type_id`, finished or not,
    /// and one per queued copy; zero without that factory.
    pub fn count_total(
        &self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
    ) -> i32 {
        let count_one = |f: &Factory| -> i32 {
            let object = f.object.as_ref().is_some_and(|o| o.type_id == type_id);
            let queued = f.queue.iter().filter(|e| e.type_id == type_id).count();
            i32::from(object).wrapping_add(queued as i32)
        };
        let house_total = self
            .factories
            .get(&FactoryHolder::House(owner, category))
            .map_or(0, count_one);
        let player_building_total: i32 = self
            .factories
            .iter()
            .filter_map(|(holder, f)| {
                matches!(holder, FactoryHolder::PlayerBuilding(_, cat) if *cat == category && f.owner == owner)
                    .then(|| count_one(f))
            })
            .fold(0i32, i32::wrapping_add);
        house_total.wrapping_add(player_building_total)
    }

    /// Number of registered factories (test helper).
    #[cfg(any(test, feature = "test-support"))]
    pub fn len(&self) -> usize {
        self.factories.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.factories.is_empty()
    }

    /// The factories in construction (`insertion_seq`) order, the order
    /// `LogicClass` runs `FactoryClass::AI` in (not the BTreeMap key order),
    /// as a list for validation and diagnostics; a walk takes
    /// [`Self::holders_insertion_ordered`], which allocates nothing.
    pub fn iter_insertion_ordered(&self) -> Vec<&Factory> {
        self.holders_insertion_ordered().map(|(_, f)| f).collect()
    }

    /// [`Self::iter_insertion_ordered`] with each factory's holder, read from
    /// the stored construction order.
    pub fn holders_insertion_ordered(
        &self,
    ) -> impl DoubleEndedIterator<Item = (FactoryHolder, &Factory)> {
        debug_assert_eq!(self.construction_order.len(), self.factories.len());
        self.construction_order
            .iter()
            .filter_map(|&(_, holder)| Some((holder, self.factories.get(&holder)?)))
    }

    /// Each of `owner`'s House-slot factories (a player's production, which
    /// the house revalidates and delivers), in construction order, with its
    /// category and types: the object's, then each queued one not yet listed.
    pub fn house_build_types(
        &self,
        owner: InternedId,
    ) -> impl Iterator<Item = (ProductionCategory, impl Iterator<Item = InternedId>)> {
        self.holders_insertion_ordered()
            .filter_map(move |(holder, f)| {
                (matches!(holder, FactoryHolder::House(..)) && f.owner == owner).then_some(f)
            })
            .map(|f| {
                let types = move || {
                    let held = f.object.iter().map(|o| o.type_id);
                    held.chain(f.queue.iter().map(|e| e.type_id))
                };
                let first_listings = types()
                    .enumerate()
                    .filter(move |&(index, type_id)| !types().take(index).any(|t| t == type_id))
                    .map(|(_, type_id)| type_id);
                (f.category, first_listings)
            })
    }

    pub fn factory(&self, holder: FactoryHolder) -> Option<&Factory> {
        self.factories.get(&holder)
    }

    /// Whether a running factory is building `entity`: its object
    /// (`FactoryClass::GetObject @ 0x004CA160`, `+0x58`) is that Techno, its
    /// rate (`+0x38`) is set and `+0x70` (completion or the user's hold) is
    /// clear. `HouseClass::AI_FindBestRallyTarget`'s test for a Hard house
    /// (`0x0050CCA2..0x0050CCDC`, every factory).
    pub fn is_building(&self, entity: u64) -> bool {
        self.factories.values().any(|factory| {
            factory
                .object
                .as_ref()
                .is_some_and(|object| object.entity_id == Some(entity))
                && factory.view().is_running()
        })
    }

    /// The factory `BuildingClass+0x524` holds for building `building`.
    pub fn building_factory(&self, building: u64) -> Option<&Factory> {
        self.factories.get(&FactoryHolder::Building(building))
    }

    /// `new FactoryClass` for building `building` (`0x0045036C..0x00450387`,
    /// ctor `0x004C98B0` appending it to the factory vector) and the create
    /// path of `FactoryClass::StartProduction @ 0x004C9C70` for `type_id`
    /// (`0x004C9D6E..0x004C9DEA`): the object is held with no rate yet and
    /// the Balance seeded from `cost`, the owner's Cost_Of. The caller
    /// constructs the object and starts its rate.
    fn create_building_factory(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        insertion_seq: u64,
        cost: i32,
    ) {
        self.insert(
            FactoryHolder::Building(building),
            Factory {
                owner,
                category,
                balance: seeded_balance(cost),
                object: Some(PendingObject {
                    type_id,
                    entity_id: None,
                    ..PendingObject::default()
                }),
                insertion_seq,
                changed: true,
                suspended: true,
                ..Factory::default()
            },
        );
    }

    pub fn pending_abandonment(&self, holder: FactoryHolder) -> Option<AbandonedObject> {
        self.factories.get(&holder)?.pending_abandonment()
    }

    /// The holders of the factories house `owner` owns, from the last in
    /// construction order to the first.
    pub fn owner_holders_last_first(&self, owner: InternedId) -> Vec<FactoryHolder> {
        self.holders_insertion_ordered()
            .rev()
            .filter(|(_, factory)| factory.owner == owner)
            .map(|(holder, _)| holder)
            .collect()
    }

    /// Test-only mutable access to the first factory in sweep order (the `factories`
    /// map is private). Used by the authoritative-hash + progress-persist tests, which
    /// live in the `world` module and so cannot reach the private map directly.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_first_mut(&mut self) -> Option<&mut Factory> {
        self.factories.values_mut().min_by_key(|f| f.insertion_seq)
    }

    /// Test-only mutable access to a specific (owner, category) factory (the map is
    /// private). Lets the production-pipeline integration tests drive the registry
    /// (now the completion authority) without running the full charge sweep.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_factory_mut(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<&mut Factory> {
        self.factories
            .get_mut(&FactoryHolder::House(owner, category))
    }

    /// Test-only mutable access to building `building`'s factory.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_building_factory_mut(&mut self, building: u64) -> Option<&mut Factory> {
        self.factories.get_mut(&FactoryHolder::Building(building))
    }

    /// Test-only: force a (owner, category) factory to the completed-and-held state
    /// (progress == `PRODUCTION_STEPS`, balance drained, suspended) — the exact state
    /// `step_all` leaves on completion, so changed-output publication
    /// fires. Returns `false` when no such (object-holding) factory exists. Reconcile
    /// the registry first so the factory exists.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_arm_ready(&mut self, owner: InternedId, category: ProductionCategory) -> bool {
        match self
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        {
            Some(f) if f.object.is_some() => {
                f.progress = PRODUCTION_STEPS;
                f.balance = 0;
                f.suspended = true;
                f.changed = true;
                true
            }
            _ => false,
        }
    }

    /// `FactoryClass::StartProduction @ 0x004C9C70` for a PRODUCE that is not
    /// a resume. With no factory for `(owner, category)` or an idle one, arm
    /// the active build (object held, progress 0, balance seeded from `cost`).
    /// Otherwise append a `QueueEntry` unless the queue already holds
    /// `max_queued` builds (`0x004C9CD5..0x004C9CE4`) or `at_build_limit`
    /// (the caller's `HouseClass::CheckBuildLimit`, `0x004C9CEA`, asked
    /// before the append).
    ///
    /// The limit is asked on the start arm too, not only on the append: native
    /// `StartProduction` reads `CheckBuildLimit` at `0x004C9CEA` before it
    /// arms anything, and an idle factory is the case where the limit binds
    /// hardest — a house at its `AirportDocks=` keeps an empty aircraft line,
    /// and every frame's PRODUCE would start another. `force` is
    /// StartNextQueued's own reissue of a type the house already paid for, and
    /// it does not waive the limit.
    ///
    /// Idle means `0x004C9C95..0x004C9CCF`: no held object, rate clear or
    /// +70 set, and an empty queue, unless `force` (StartNextQueued's
    /// Begin_Production, `0x004CA60A`, passes it as `shouldQueue`). So a
    /// PRODUCE reaching a Factory that holds nothing but still has a queue
    /// (a forced promotion that Begin_Production refused) joins that queue's
    /// tail rather than jumping it. Two native create arms are left out:
    /// a BuildingType always creates (`0x004C9C95`), which the caller covers
    /// by abandoning first while building strips never queue, and Phobos
    /// `BuildingProductionQueue` jumps past it (hook `0x4C9C7B` ->
    /// `0x004C9C9E`) to this test; and a held, unsuspended object at rate 0
    /// creates over itself, unreachable since a held build's rate is at least
    /// 1. The create path leaves +5C alone: a cash
    /// stall from an abandoned build stays until the new build's first step.
    ///
    /// A freshly-armed build has no rate yet; the caller constructs its Techno
    /// and [`Factory::resume`] arms it. `cost` is resolved by the caller
    /// (which holds `&rules`) so this stays `&sim`-free.
    fn enqueue_at(
        &mut self,
        holder: FactoryHolder,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        enqueue_order: u64,
        cost: i32,
        max_queued: i32,
        at_build_limit: bool,
        force: bool,
    ) -> EnqueueOutcome {
        if let Some(f) = self.factories.get_mut(&holder) {
            let idle = f.object.is_none()
                && (force || (f.queue.is_empty() && (f.step_rate_frames == 0 || f.suspended)));
            // 0x004C9CEA reads CheckBuildLimit before either arm. An idle line
            // is where it binds hardest: nothing is building, so the house asks
            // again every frame, and an AirportBound aircraft at its
            // AirportDocks would otherwise start one more each time.
            if idle && at_build_limit {
                return EnqueueOutcome::AppendRefused;
            }
            if !idle {
                if i32::try_from(f.queue.len()).unwrap_or(i32::MAX) >= max_queued || at_build_limit
                {
                    return EnqueueOutcome::AppendRefused;
                }
                f.queue.push_back(QueueEntry {
                    type_id,
                    enqueue_order,
                });
                return EnqueueOutcome::Queued;
            }
            // Idle-but-registered -> re-arm the active build (4C9CD5..4C9DEA).
            f.progress = 0;
            f.step_rate_frames = 0;
            f.step_timer = CdTimer::default();
            f.balance = seeded_balance(cost);
            f.object = Some(PendingObject {
                type_id,
                entity_id: None,
                ..PendingObject::default()
            });
            // StartProduction4C9D72 stops the new head until Resume.
            f.suspended = true;
            f.changed = true;
            return EnqueueOutcome::Started;
        }
        // No factory yet -> create one with the active build armed, under the
        // same 0x004C9CEA limit. Native StartProduction reads CheckBuildLimit
        // before its create arm too, so a house at its limit keeps its line
        // from being armed even though FindFactory answered.
        if at_build_limit {
            return EnqueueOutcome::AppendRefused;
        }
        self.insert(
            holder,
            Factory {
                owner,
                category,
                progress: 0,
                step_rate_frames: 0,
                step_timer: CdTimer::default(),
                balance: seeded_balance(cost),
                object: Some(PendingObject {
                    type_id,
                    entity_id: None,
                    ..PendingObject::default()
                }),
                on_hold: false,
                suspended: true,
                auto_resume_blocked: true,
                queue: VecDeque::new(),
                insertion_seq: enqueue_order,
                changed: true,
            },
        );
        EnqueueOutcome::Started
    }

    pub fn automatic_resume_pending(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> bool {
        self.factories
            .get(&FactoryHolder::House(owner, category))
            .is_some_and(|factory| factory.suspended && !factory.auto_resume_blocked)
    }

    /// The type and suspension state of the category's held object.
    pub fn active_object(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<(InternedId, bool)> {
        let f = self.factories.get(&FactoryHolder::House(owner, category))?;
        let object = f.object.as_ref()?;
        Some((object.type_id, f.suspended))
    }

    /// Headless fixtures explicitly supply a strip; ordinary frame effects
    /// never infer one from Factory state. Fixture ordering is category order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn strip_visits_for_test(&self, owner: InternedId) -> Vec<super::ProductionFactoryVisit> {
        let mut visits: Vec<_> = self
            .factories
            .iter()
            .filter_map(|(holder, factory)| {
                if !matches!(holder, FactoryHolder::House(house, _) if *house == owner) {
                    return None;
                }
                Some(super::ProductionFactoryVisit {
                    type_id: factory.object.as_ref()?.type_id,
                    category: factory.category,
                    construction_order: factory.insertion_seq,
                })
            })
            .collect();
        visits.sort_by_key(|visit| visit.category);
        visits
    }
}

impl FactoryEdit<'_> {
    pub fn update_build_rate(&mut self, holder: FactoryHolder, time_to_build: i32) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            factory.set_rate(time_to_build);
        }
    }

    /// Move an existing building-attached factory to an empty building slot.
    pub fn transfer_building_factory_attachment(&mut self, from: u64, to: u64) -> bool {
        let destination = FactoryHolder::Building(to);
        if self.registry.factories.contains_key(&destination) {
            return false;
        }
        let Some(factory) = self.registry.remove(FactoryHolder::Building(from)) else {
            return false;
        };
        self.registry.insert(destination, factory);
        true
    }

    /// Delete `building`'s factory without abandoning its held product.
    pub fn remove_building_factory(&mut self, building: u64) -> Option<Factory> {
        self.registry.remove(FactoryHolder::Building(building))
    }

    pub fn reset_for_abandon(&mut self, holder: FactoryHolder, frame: u32) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            let _ = factory.abandon_production(frame);
        }
    }

    /// Clear `holder`'s held object pointer after product disposal completes.
    pub fn finish_abandon(&mut self, holder: FactoryHolder) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            factory.object = None;
        }
    }

    /// Remove `holder`'s factory once its product has been abandoned or delivered.
    pub fn remove_factory(&mut self, holder: FactoryHolder) {
        self.registry.remove(holder);
    }

    /// Put `(owner, category)`'s running build on hold.
    pub fn suspend(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        frame: u32,
        user: bool,
    ) -> bool {
        self.suspend_holder(FactoryHolder::House(owner, category), frame, user)
    }

    pub fn suspend_holder(&mut self, holder: FactoryHolder, frame: u32, user: bool) -> bool {
        self.registry
            .factories
            .get_mut(&holder)
            .is_some_and(|f| f.suspend(user, frame))
    }

    /// Resume a suspended factory build with the resolved total build time and
    /// available funds.
    pub fn resume(
        &mut self,
        holder: FactoryHolder,
        time_to_build: i32,
        frame: u32,
        held_start: bool,
        available_money: i32,
    ) -> bool {
        self.registry
            .factories
            .get_mut(&holder)
            .is_some_and(|factory| {
                factory.resume(time_to_build, frame, held_start, available_money)
            })
    }

    /// Release a completed product without deleting its slot or queue.
    pub fn complete_production(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        frame: u32,
    ) -> bool {
        self.complete_production_holder(FactoryHolder::House(owner, category), frame)
    }

    pub fn complete_production_holder(&mut self, holder: FactoryHolder, frame: u32) -> bool {
        let Some(factory) = self.registry.factories.get_mut(&holder) else {
            return false;
        };
        if factory.progress != PRODUCTION_STEPS {
            return false;
        }
        factory.object = None;
        factory.suspended = true;
        factory.changed = true;
        factory.progress = 0;
        factory.step_rate_frames = 0;
        factory.step_timer.start(frame as i32, 0);
        true
    }

    pub fn start_next_queued(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<InternedId> {
        self.start_next_queued_holder(FactoryHolder::House(owner, category))
    }

    pub fn start_next_queued_holder(&mut self, holder: FactoryHolder) -> Option<InternedId> {
        self.registry
            .factories
            .get_mut(&holder)?
            .start_next_queued()
    }

    pub fn remove_queued(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        index: usize,
    ) {
        if let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        {
            factory.queue.remove(index);
        }
    }

    /// Link the constructed limbo entity ID and start price to the active product.
    pub fn link_active_entity(
        &mut self,
        holder: FactoryHolder,
        entity_id: u64,
        start_price: i32,
    ) -> Option<u64> {
        let factory = self.registry.factories.get_mut(&holder)?;
        let object = factory.object.as_mut()?;
        if object.entity_id.is_none() {
            object.entity_id = Some(entity_id);
            factory.balance = seeded_balance(start_price);
        }
        object.entity_id
    }

    pub fn mark_commander_order(&mut self, owner: InternedId, category: ProductionCategory) {
        if let Some(object) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
            .and_then(|factory| factory.object.as_mut())
        {
            object.commander_order = true;
        }
    }

    /// Claim the local completion notification edge once for the active finished product.
    pub fn account_completed_object_once(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> bool {
        self.account_completed_holder_once(FactoryHolder::House(owner, category))
    }

    pub fn account_completed_holder_once(&mut self, holder: FactoryHolder) -> bool {
        let Some(factory) = self.registry.factories.get_mut(&holder) else {
            return false;
        };
        if factory.progress < PRODUCTION_STEPS {
            return false;
        }
        let Some(object) = factory.object.as_mut() else {
            return false;
        };
        if object.completion_accounted {
            return false;
        }
        object.completion_accounted = true;
        true
    }

    /// Validate the strip link's construction order, consume the changed latch,
    /// and report whether a completed product is held.
    pub fn take_changed_complete(
        &mut self,
        owner: InternedId,
        visit: super::ProductionFactoryVisit,
    ) -> bool {
        let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, visit.category))
        else {
            return false;
        };
        factory.insertion_seq == visit.construction_order
            && std::mem::take(&mut factory.changed)
            && factory.progress >= PRODUCTION_STEPS
            && factory.object.is_some()
    }

    /// Resolve one due cadence step proposed by [`super::scheduler::ProductionFrameSweep`].
    pub(crate) fn resolve_cadence_step(
        &mut self,
        holder: FactoryHolder,
        frame: u32,
        charge: i32,
        paid: bool,
    ) -> StepOutcome {
        let Some(factory) = self.registry.factories.get_mut(&holder) else {
            return StepOutcome::Idle;
        };
        factory
            .step_timer
            .start(frame as i32, i32::from(factory.step_rate_frames));
        factory.on_hold = false;
        let outcome = factory.apply_step_result(charge, paid);
        if matches!(outcome, StepOutcome::Completed) {
            factory.step_rate_frames = 0;
            factory.step_timer.start(frame as i32, 0);
        }
        outcome
    }

    /// Resolve one instant-build step proposed by [`super::scheduler::ProductionFrameSweep`].
    pub(crate) fn resolve_instant_step(
        &mut self,
        holder: FactoryHolder,
        frame: u32,
        charge: i32,
        paid: bool,
    ) -> StepOutcome {
        let Some(factory) = self.registry.factories.get_mut(&holder) else {
            return StepOutcome::Idle;
        };
        factory.on_hold = false;
        let outcome = factory.apply_step_result(charge, paid);
        if factory.progress >= PRODUCTION_STEPS {
            factory.step_rate_frames = 0;
            factory.step_timer.start(frame as i32, 0);
        }
        outcome
    }

    /// Clear rate and timer when an instant-build sweep encounters a factory
    /// already at final stage.
    pub(crate) fn settle_completed_timer(&mut self, holder: FactoryHolder, frame: u32) {
        if let Some(factory) = self.registry.factories.get_mut(&holder)
            && factory.progress >= PRODUCTION_STEPS
        {
            factory.step_rate_frames = 0;
            factory.step_timer.start(frame as i32, 0);
        }
    }

    /// Cancel one queued copy, all queued copies, or the active build in
    /// `(owner, category)`'s House slot.
    pub fn cancel_one(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: Option<InternedId>,
        all: bool,
        build_cat: Option<BuildCategory>,
        building_queue: bool,
    ) -> CancelOutcome {
        self.cancel_one_holder(
            FactoryHolder::House(owner, category),
            type_id,
            all,
            build_cat,
            building_queue,
        )
    }

    pub fn cancel_one_holder(
        &mut self,
        holder: FactoryHolder,
        type_id: Option<InternedId>,
        all: bool,
        build_cat: Option<BuildCategory>,
        building_queue: bool,
    ) -> CancelOutcome {
        let Some(f) = self.registry.factories.get_mut(&holder) else {
            return CancelOutcome::NoMatch;
        };
        // Indexed BuildCat0 first removes matching queued types. Nonzero
        // Building BuildCat and the -1 wildcard skip this arm4FAAC4..4FAB0B.
        // Phobos' `HouseClass_AbandonProduction_RewriteForBuilding @
        // 0x004FAAD8` replaces the 8-byte `test ecx,ecx / jne 0x004FABF6` at
        // the head of that arm, so a structure cancel removes one queued copy
        // before the held-product match. The compared value is computed here,
        // not passed in: `0x004FAA3A..0x004FAA58` loads the type's own
        // BuildCat (`[pType+0xE08]`) only for the two building RTTIs and
        // stores 0 otherwise, as it does for a negative index at
        // `0x004FAA29`. A `BuildingType` with no `BuildCat=` is 0 too
        // (constructor `0x0045DD9A`/`0x0045DDC7`), which is VERA's `None`.
        // The rewrite is unconditional in Phobos. VERA's own building queue
        // option reproduces it in a default build: with a multi-copy structure
        // queue, ABANDON_ALL must drain every queued copy of the clicked type
        // before abandoning the active build. Without either, a nonzero
        // BuildCat skips the arm and only the held product goes (`0x004FABF6`).
        let structure_abandon = cfg!(feature = "phobos") || building_queue;
        // Phobos' own guard inside that rewrite: a single cancel on a structure
        // strip holding no product skips the removal and takes the null-held
        // admit at `0x004FAB64`.
        let null_held_structure_skip = build_cat.is_some() && !all && f.object.is_none();
        let removes_queued_copies =
            build_cat.is_none() || (structure_abandon && !null_held_structure_skip);
        // The rewrite is only reached past `0x004FAAC5..0x004FAAD2` (a queued
        // entry and an index). Its structure ABANDON_ALL ends at CheckSame
        // (`0x004FAB3D`), whose null-held test (`0x004FAB45`) returns at
        // `0x004FAC9B`, so with nothing held it never reaches the admit.
        let rewrite_returns_null_held = structure_abandon
            && build_cat.is_some()
            && all
            && f.object.is_none()
            && type_id.is_some()
            && !f.queue.is_empty();
        let mut removed = false;
        // `FactoryClass::RemoveFromQueue @ 0x004CA620` (4FAAEE, and 4FAB04 per
        // copy for ABANDON_ALL) removes the first queued copy, keeping order.
        if let Some(type_id) = type_id
            && removes_queued_copies
        {
            while let Some(index) = f.queue.iter().position(|entry| entry.type_id == type_id) {
                f.queue.remove(index);
                removed = true;
                if !all {
                    return CancelOutcome::QueuedRemoved;
                }
            }
        }
        if f.object
            .as_ref()
            .is_some_and(|object| type_id.is_none_or(|type_id| object.type_id == type_id))
        {
            return CancelOutcome::AbandonedActive(f.pending_abandonment().unwrap());
        }
        //4FAB45 NULL-held indexed BuildCat0 refuses. Wildcard and nonzero
        //BuildCat proceed to the ordinary prefix and queue-count policy.
        if f.object.is_none()
            && (type_id.is_none() || build_cat.is_some())
            && !rewrite_returns_null_held
        {
            return CancelOutcome::AdmittedEmpty;
        }
        if removed {
            CancelOutcome::QueuedRemoved
        } else {
            CancelOutcome::NoMatch
        }
    }
}

/// A native oracle row's `Time_To_Build` inputs (the keys
/// `tools/spatial_oracle/time_to_build.py` writes; the cadence oracle reuses them).
#[cfg(any(test, feature = "test-support"))]
pub fn native_time_to_build_inputs(row: &serde_json::Value) -> TimeToBuildInputs {
    let bits32 = |key: &str| NativeF32Bits::from_bits(row[key].as_u64().unwrap() as u32);
    let bits64 = |key: &str| NativeF64Bits::from_bits(row[key].as_u64().unwrap());
    let int = |key: &str| row[key].as_i64().unwrap() as i32;
    TimeToBuildInputs {
        cost: int("cost"),
        build_speed: bits64("build_speed_bits"),
        country_multiplier: bits32("country_bits"),
        build_time_multiplier: bits32("btm_bits"),
        power_output: int("power_output"),
        power_drain: int("power_drain"),
        low_power_penalty: bits32("penalty_bits"),
        min_low_power_speed: bits32("min_speed_bits"),
        max_low_power_speed: bits32("max_speed_bits"),
        factory_count: int("factory_count"),
        multiple_factory: bits32("multiple_factory_bits"),
        // The native wall test also requires a Building (`0x006F491E`).
        wall: row["kind"] == "building" && row["wall"].as_bool().unwrap(),
        wall_coefficient: bits64("wall_coefficient_bits"),
    }
}

/// The native `Time_To_Build` oracle rows: each row's inputs, the original's
/// result, and the row itself.
#[cfg(any(test, feature = "test-support"))]
fn native_time_to_build_rows() -> Vec<(TimeToBuildInputs, i32, serde_json::Value)> {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/time_to_build.json",
    ))
    .expect("oracle rows");
    rows.into_iter()
        .map(|row| {
            let native = row["time_to_build"].as_i64().unwrap() as i32;
            (native_time_to_build_inputs(&row), native, row)
        })
        .collect()
}

/// The native build-start and step-cadence oracle
/// (`tools/spatial_oracle/factory_cadence.py`): `starts` rows run the build
/// start alone, `builds` rows then run `FactoryClass::AI` once per frame.
#[cfg(any(test, feature = "test-support"))]
pub fn native_factory_cadence() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/factory_cadence.json")
}

/// One representation adapter for the consumed E2 held-head controls.
#[cfg(all(test, tests_sim_production_core))]
fn native_e2_head(
    production: &ProductionState,
    wallets: &BTreeMap<InternedId, super::scheduler::CreditWallet>,
    owner: InternedId,
    type_id: InternedId,
) -> serde_json::Value {
    let holder = FactoryHolder::House(owner, ProductionCategory::Infantry);
    let f = production.factories().factory(holder).unwrap();
    serde_json::json!({
        "stage": f.progress, "rate": f.step_rate_frames,
        "timer_start": f.step_timer.start_frame(), "timer_duration": f.step_timer.duration(),
        "balance": f.balance, "on_hold": f.on_hold, "suspended": f.suspended,
        "changed": f.changed, "latch": f.auto_resume_blocked, "credits": wallets[&owner].credits(),
        "spent": wallets[&owner].spent_credits(),
        "held_type": f.object.as_ref().map(|obj| { assert_eq!(obj.type_id, type_id); "E2" }),
        "held_id": f.object.as_ref().and_then(|obj| obj.entity_id),
        "queue": f.queue.iter().map(|entry| { assert_eq!(entry.type_id, type_id); "E2" }).collect::<Vec<_>>()
    })
}

#[cfg(all(test, tests_sim_production_core))]
#[path = "ares_build_time_tests.rs"]
mod ares_build_time_tests;

#[cfg(all(test, tests_sim_production_core))]
mod tests {
    use super::*;
    use crate::sim::production::scheduler::CreditWallet;

    #[test]
    fn type_base_duration_matches_executed_pending_production_controls() {
        let corpus = crate::test_fixture::json("tools/sidebar_oracle/pending_production.json");
        let rows = corpus["numeric_controls"].as_array().unwrap();
        let mut compared = 0;
        for row in rows {
            let Some(expected) = row["base_duration_i32"].as_i64() else {
                continue;
            };
            let inputs = &row["inputs"];
            let speed = u64::from_str_radix(inputs["build_speed_bits"].as_str().unwrap(), 16)
                .unwrap()
                .swap_bytes();
            assert_eq!(
                type_base_build_time(
                    inputs["cost"].as_i64().unwrap() as i32,
                    NativeF64Bits::from_bits(speed),
                ),
                expected as i32,
                "{}: base build duration",
                row["name"],
            );
            compared += 1;
        }
        assert_eq!(compared, 7);
    }

    /// Whole original Suspend/Resume and following frame sweep, including the
    /// short-wallet return AFTER unpausing and the affordable held-start tail.
    #[test]
    fn system_hold_resume_kernels_match_native() {
        use crate::sim::rng::trace_draws;

        let corpus = crate::test_fixture::json("tools/sidebar_oracle/factory_system_hold.json");
        let rows = corpus["resume"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        let owner = InternedId::from_index(1);
        let type_id = InternedId::from_index(2);
        let category = ProductionCategory::Infantry;
        let holder = FactoryHolder::House(owner, category);
        let int = |state: &serde_json::Value, key: &str| state[key].as_i64().unwrap() as i32;
        let mut phases = 0;
        for row in rows {
            let initial = &row["initial"]["factory"];
            let factory = Factory {
                owner,
                category,
                progress: int(initial, "stage") as u16,
                step_rate_frames: int(initial, "rate") as u16,
                step_timer: CdTimer::from_raw(
                    int(initial, "timer_start"),
                    int(initial, "timer_duration"),
                ),
                balance: int(initial, "balance"),
                object: Some(PendingObject {
                    type_id,
                    entity_id: initial["held_id"].as_u64(),
                    ..Default::default()
                }),
                on_hold: initial["on_hold"].as_bool().unwrap(),
                suspended: initial["suspended"].as_bool().unwrap(),
                changed: initial["changed"].as_bool().unwrap(),
                queue: VecDeque::from([QueueEntry {
                    type_id,
                    enqueue_order: 1,
                }]),
                ..Default::default()
            };
            let mut production = prod_with(owner, category, factory);
            let mut wallets = BTreeMap::from([(
                owner,
                CreditWallet::with_spent(int(initial, "credits"), int(initial, "spent")),
            )]);
            assert_eq!(native_e2_head(&production, &wallets, owner, type_id), *initial);
            for phase in row["phases"].as_array().unwrap() {
                let name = phase["name"].as_str().unwrap();
                let frame = phase["after"]["frame"].as_u64().unwrap() as u32;
                let label = format!("{} {name}", row["name"]);
                let ((), draws) = trace_draws(|| match name {
                    "system_suspend_kernel" => {
                        assert!(production.edit_factories().suspend(owner, category, frame, false))
                    }
                    "external_spend_wallet" => {
                        let wallet = wallets.get_mut(&owner).unwrap();
                        wallet.spend_money(wallet.credits());
                    }
                    "resume_kernel" => {
                        let calls = phase["calls"].as_array().unwrap();
                        let time_to_build = calls
                            .iter()
                            .find(|c| c["name"] == "time_to_build")
                            .unwrap()["return_eax_raw"]
                            .as_i64()
                            .unwrap() as i32;
                        let native_return = calls
                            .iter()
                            .find(|c| c["name"] == "set_production_rate")
                            .unwrap()["return_low_byte"]
                            .as_u64()
                            .unwrap()
                            != 0;
                        let actual = production.edit_factories().resume(
                            holder,
                            time_to_build,
                            frame,
                            row["inputs"]["held_start"].as_bool().unwrap(),
                            wallets[&owner].credits(),
                        );
                        assert_eq!(actual, native_return, "{label}");
                    }
                    "same_frame_factory_ai" | "next_frame_factory_ai" => {
                        production.step_with_wallets(&mut wallets, frame, &[]);
                    }
                    other => panic!("unconsumed native phase {other}"),
                });
                assert!(draws.is_empty(), "{label}: kernel has no RNG draws");
                assert_eq!(phase["rng"]["unchanged"], true, "{label}");
                assert_eq!(phase["rng"]["raw_advance_count"], 0, "{label}");
                assert_eq!(
                    native_e2_head(&production, &wallets, owner, type_id),
                    phase["after"]["factory"],
                    "{label}"
                );
                phases += 1;
            }
            assert_eq!(
                row["rng_before"], row["rng_after"],
                "all three native buffers"
            );
        }
        assert_eq!(phases, 18);
    }

    // ---- P3 set_rate / charge tests ----

    /// A fresh armed factory holding `cost` credits of work.
    fn armed_factory(cost: i32) -> Factory {
        Factory {
            object: Some(PendingObject::default()),
            balance: cost,
            ..Factory::default()
        }
    }

    #[test]
    fn sweep_order_survives_ties_replacement_removal_and_reload() {
        let mut registry = FactoryRegistry::default();
        let building = FactoryHolder::Building;
        let factory = |insertion_seq| Factory {
            insertion_seq,
            ..Factory::default()
        };
        registry.insert(building(3), factory(7));
        registry.insert(building(1), factory(7));
        registry.insert(building(2), factory(9));
        registry.insert(building(4), factory(2));
        registry.insert(building(2), factory(3));
        registry.remove(building(4)).unwrap();

        let bytes = crate::util::save_codec::serialize(&registry).unwrap();
        let restored: FactoryRegistry = crate::util::save_codec::deserialize(&bytes).unwrap();
        for state in [&registry, &restored] {
            let holders: Vec<_> = (0..state.len())
                .map(|i| state.factory_in_order(i).unwrap().0)
                .collect();
            assert_eq!(holders, [building(2), building(1), building(3)]);
            assert!(state.factory_in_order(state.len()).is_none());
        }
    }

    #[test]
    fn start_rate_matches_the_native_start() {
        let oracle = native_factory_cadence();
        let start_frame = oracle["start_frame"].as_u64().unwrap() as u32;
        let starts = oracle["starts"].as_array().unwrap();
        for row in starts.iter().chain(oracle["builds"].as_array().unwrap()) {
            let native = row["time_to_build"].as_i64().unwrap() as i32;
            assert_eq!(
                time_to_build(&native_time_to_build_inputs(row)),
                native,
                "{row}"
            );
            let mut f = armed_factory(native_time_to_build_inputs(row).cost);
            f.suspended = true;
            let started = f.resume(
                native,
                start_frame,
                false,
                row["credits"].as_i64().unwrap() as i32,
            );
            assert_eq!(started, row["after_start"]["started"].as_bool().unwrap());
            let after = &row["after_start"];
            let int = |key: &str| after[key].as_i64().unwrap() as i32;
            assert_eq!(
                (i32::from(f.step_rate_frames), f.step_timer),
                (
                    int("rate"),
                    CdTimer::started(int("timer_start"), int("timer_duration"))
                ),
                "Time_To_Build {native}"
            );
        }
    }

    #[test]
    fn factory_hold_resume_matches_native_paid_boundaries() {
        let corpus = crate::test_fixture::json("tools/sidebar_oracle/factory_hold_resume.json");
        let controls = corpus["controls"].as_array().unwrap();
        assert_eq!(controls.len(), 3);
        let owner = InternedId::from_index(1);
        let type_id = InternedId::from_index(2);
        let category = ProductionCategory::Infantry;
        let holder = FactoryHolder::House(owner, category);
        for row in controls {
            let initial = &row["initial"]["factory"];
            let int = |state: &serde_json::Value, key: &str| state[key].as_i64().unwrap() as i32;
            assert_eq!(initial["held_type"], "E2");
            let mut production = prod_with(
                owner,
                category,
                Factory {
                    owner,
                    category,
                    progress: int(initial, "stage") as u16,
                    step_rate_frames: int(initial, "rate") as u16,
                    step_timer: CdTimer::started(
                        int(initial, "timer_start"),
                        int(initial, "timer_duration"),
                    ),
                    balance: int(initial, "balance"),
                    object: Some(PendingObject {
                        type_id,
                        entity_id: initial["held_id"].as_u64(),
                        ..Default::default()
                    }),
                    on_hold: initial["on_hold"].as_bool().unwrap(),
                    suspended: initial["suspended"].as_bool().unwrap(),
                    changed: initial["changed"].as_bool().unwrap(),
                    queue: initial["queue"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|name| {
                            assert_eq!(name, "E2");
                            QueueEntry {
                                type_id,
                                enqueue_order: 1,
                            }
                        })
                        .collect(),
                    ..Default::default()
                },
            );
            let mut wallets = BTreeMap::from([(
                owner,
                CreditWallet::with_spent(int(initial, "credits"), int(initial, "spent")),
            )]);
            let project =
                |prod: &ProductionState, wallets: &BTreeMap<InternedId, CreditWallet>| {
                    native_e2_head(prod, wallets, owner, type_id)
                };
            let normalized = |state: &serde_json::Value| state["factory"].clone();
            for phase in row["phases"].as_array().unwrap() {
                let label = format!("{} {}", row["name"], phase["name"]);
                assert_eq!(
                    project(&production, &wallets),
                    normalized(&phase["before"]),
                    "{label} before"
                );
                let frame = phase["before"]["frame"].as_u64().unwrap() as u32;
                let ttb = || {
                    let call = phase["calls"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|call| call["name"] == "time_to_build")
                        .expect("original Time_To_Build output supplies the kernel input");
                    assert_eq!(call["held_object"], true, "{label} original TTB receiver");
                    call["return_eax_raw"].as_u64().unwrap() as u32 as i32
                };
                match phase["name"].as_str().unwrap() {
                    "suspend_receive" => {
                        assert!(production.edit_factories().suspend(owner, category, frame, true));
                    }
                    "rate_refresh" => production.edit_factories().update_build_rate(holder, ttb()),
                    "resume_receive" => {
                        production.edit_factories().resume(
                            holder,
                            ttb(),
                            frame,
                            false,
                            wallets[&owner].credits(),
                        );
                    }
                    "completed_same_type_begin" => {
                        production.edit_factories().resume(
                            holder,
                            0,
                            frame,
                            false,
                            wallets[&owner].credits(),
                        );
                    }
                    "spend_wallet" => {
                        let wallet = wallets.get_mut(&owner).unwrap();
                        wallet.spend_money(wallet.credits());
                    }
                    "paused_ai" | "refreshed_paused_ai" | "same_frame_ai" | "next_frame_ai" => {
                        production.step_with_wallets(&mut wallets, frame, &[]);
                    }
                    "right_select" | "left_select" => {}
                    name => panic!("unconsumed native phase {name}"),
                }
                assert_eq!(
                    project(&production, &wallets),
                    normalized(&phase["after"]),
                    "{label} after"
                );
            }
        }
    }

    // ---- P4 cancel / refund / FIFO tests ----

    /// Insert a factory at (owner, category) into a registry (test helper).
    fn reg_with(owner: InternedId, category: ProductionCategory, f: Factory) -> FactoryRegistry {
        let mut reg = FactoryRegistry::default();
        reg.insert(
            FactoryHolder::House(owner, category),
            Factory {
                owner,
                category,
                ..f
            },
        );
        reg
    }

    fn prod_with(owner: InternedId, category: ProductionCategory, f: Factory) -> ProductionState {
        let mut production = ProductionState::default();
        *production.factories_mut_for_test() = reg_with(owner, category, f);
        production
    }

    /// Test queue entry of `ty` (stamp/ETA irrelevant to these direct-call unit tests).
    fn qe(ty: InternedId) -> QueueEntry {
        QueueEntry {
            type_id: ty,
            enqueue_order: 0,
        }
    }

    /// Original whole BuildingLimbo reaches this reset with the held pointer
    /// still visible at Infantry's scalar-destructor entry. Compare its
    /// executed state, including timer anchors and suspension, before the
    /// world owner completes disposal/PointerExpired. Native Resume's +71
    /// latch remains separate from VERA's existing user-hold model.
    #[test]
    fn abandon_reset_matches_native_sale_destructor_boundary() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/factory_sale_queue.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in native["controls"].as_array().unwrap() {
            let Some(checkpoint) = row["checkpoints"]
                .as_array()
                .unwrap()
                .iter()
                .find(|checkpoint| checkpoint["event"] == "infantry_destructor_entry")
            else {
                continue;
            };
            let input = &row["initial"];
            let expected = &checkpoint["state"];
            let int = |state: &serde_json::Value, key: &str| state[key].as_i64().unwrap() as i32;
            let product = PendingObject {
                entity_id: input["held_id"].as_u64(),
                ..Default::default()
            };
            let mut factory = Factory {
                object: Some(product.clone()),
                progress: int(input, "stage") as u16,
                balance: int(input, "balance"),
                step_rate_frames: int(input, "rate") as u16,
                step_timer: CdTimer::from_raw(
                    int(&input["timer"], "start"),
                    int(&input["timer"], "duration"),
                ),
                suspended: int(input, "suspended") != 0,
                on_hold: int(input, "cash_stall") != 0,
                ..Default::default()
            };
            let abandoned = factory
                .abandon_production(int(expected, "frame") as u32)
                .unwrap();
            assert_eq!(abandoned.balance, int(input, "balance"));
            assert_eq!(
                factory.object.as_ref().unwrap().entity_id,
                product.entity_id
            );
            assert!(expected["held_present"].as_bool().unwrap());
            assert_eq!(i32::from(factory.progress), int(expected, "stage"));
            assert_eq!(factory.balance, int(expected, "balance"));
            assert_eq!(i32::from(factory.step_rate_frames), int(expected, "rate"));
            assert_eq!(
                factory.step_timer,
                CdTimer::from_raw(
                    int(&expected["timer"], "start"),
                    int(&expected["timer"], "duration")
                )
            );
            assert_eq!(factory.suspended, int(expected, "suspended") != 0);
            assert_eq!(factory.on_hold, int(expected, "cash_stall") != 0);
            compared += 1;
        }
        assert_eq!(compared, 2);
    }

    /// ABANDON_ALL on a structure under that rewrite drains every queued copy
    /// and then falls to the held-product match, as the mobile arm already does.
    #[test]
    fn cancel_all_structures_drain_the_queue_then_the_held_product() {
        let owner = InternedId::default();
        let a = InternedId::from_index(1);
        let b = InternedId::from_index(2);
        let f = Factory {
            owner,
            category: ProductionCategory::Building,
            object: Some(PendingObject {
                type_id: a,
                entity_id: None,
                ..PendingObject::default()
            }),
            balance: 600,
            progress: 20,
            queue: std::collections::VecDeque::from(vec![qe(a), qe(b), qe(a)]),
            ..Factory::default()
        };
        let mut reg = reg_with(owner, ProductionCategory::Building, f);
        let outcome = reg.edit().cancel_one(
            owner,
            ProductionCategory::Building,
            Some(a),
            true,
            Some(BuildCategory::Power),
            false,
        );
        let queue: Vec<InternedId> = reg
            .view(owner, ProductionCategory::Building)
            .unwrap()
            .queue
            .iter()
            .map(|e| e.type_id)
            .collect();
        if cfg!(feature = "phobos") {
            assert!(matches!(outcome, CancelOutcome::AbandonedActive(_)));
            assert_eq!(queue, vec![b], "both queued copies drain, B stays");
        } else {
            assert!(matches!(outcome, CancelOutcome::AbandonedActive(_)));
            assert_eq!(queue, vec![a, b, a], "vanilla leaves the queue intact");
        }
    }

    /// VERA's Building Production Queue is a player option available in a
    /// default build. Shift + right-click sends ABANDON_ALL for the clicked
    /// type, which must drain every queued copy of that type before the held
    /// product, exactly as Phobos' unconditional rewrite does. Without the
    /// option the default build keeps vanilla's queue-intact behavior.
    #[test]
    fn building_queue_option_drains_copies_in_a_default_build() {
        let owner = InternedId::default();
        let a = InternedId::from_index(1);
        let b = InternedId::from_index(2);
        let factory = || Factory {
            owner,
            category: ProductionCategory::Building,
            object: Some(PendingObject {
                type_id: a,
                entity_id: None,
                ..PendingObject::default()
            }),
            balance: 600,
            progress: 20,
            queue: std::collections::VecDeque::from(vec![qe(a), qe(b), qe(a)]),
            ..Factory::default()
        };
        let drain = |building_queue: bool| {
            let mut reg = reg_with(owner, ProductionCategory::Building, factory());
            let outcome = reg.edit().cancel_one(
                owner,
                ProductionCategory::Building,
                Some(a),
                true,
                Some(BuildCategory::Power),
                building_queue,
            );
            let queue: Vec<InternedId> = reg
                .view(owner, ProductionCategory::Building)
                .unwrap()
                .queue
                .iter()
                .map(|e| e.type_id)
                .collect();
            (outcome, queue)
        };

        // With the option on, both A copies drain before the active A is
        // abandoned, and B stays — in every build, Phobos or default.
        let (outcome, queue) = drain(true);
        assert!(matches!(outcome, CancelOutcome::AbandonedActive(_)));
        assert_eq!(queue, vec![b], "all copies of the clicked type drain");

        // With it off, only a default build keeps vanilla's queue intact;
        // Phobos drains regardless because its rewrite is unconditional.
        let (_, queue) = drain(false);
        if cfg!(feature = "phobos") {
            assert_eq!(queue, vec![b]);
        } else {
            assert_eq!(queue, vec![a, b, a], "no option keeps vanilla behavior");
        }
    }

    /// Original `TechnoClass::Time_To_Build @ 0x006F47A0` totals from
    /// `tools/spatial_oracle/time_to_build.py` (Unicorn on the retail
    /// executable): stock costs and multipliers per class, other BuildSpeed and
    /// country values, power ratios and clamps, factory counts and walls.
    #[test]
    fn time_to_build_matches_the_native_oracle() {
        let rows = native_time_to_build_rows();
        assert_eq!(rows.len(), 332);
        for (inputs, native, row) in &rows {
            assert_eq!(time_to_build(inputs), *native, "{row}");
        }
    }

    // ---- P5a category_for_object routing delegate ----
}
