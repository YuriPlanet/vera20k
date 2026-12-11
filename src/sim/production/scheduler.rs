// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Vertical production scheduling and hook state machines.
//!
//! Owns the rules that decide when production queues advance, stall, suspend,
//! auto-resume, promote, refresh rates, and publish completions:
//! - [`ProductionFrameSweep`]: per-tick construction-order cadence stepping and
//!   instant-build progression, yielding concrete [`PendingStepCharge`] items
//!   for the house credit owner to accept or reject.
//! - [`QueueUpdateCategories`] & [`ProductionState::apply_queue_update`]: queue
//!   revalidation when factory buildings go online/offline or change hands.
//! - [`ProductionState::rate_refresh_targets`] & [`ProductionState::apply_rate_refresh`]:
//!   power and rule-change build-rate recalculation without disturbing armed timers.
//! - [`ProductionState::collect_published_completions`] & [`ProductionState::plan_strip_recheck`]:
//!   strip completion publication and tech-tree recheck planning.

use std::collections::BTreeMap;

use crate::rules::ares_production::ProductionTypeRules;
use crate::sim::intern::InternedId;

use super::factory::{
    AbandonedObject, FactoryHolder, PRODUCTION_STEPS, PendingObject, ProductionState, StepOutcome,
    TimeToBuildInputs, ares_time_to_build, factory_kind_bit, time_to_build,
};
use super::production_types::{ProductionCategory, ProductionFactoryVisit};

/// One instant-build request queued after the normal cadence sweep for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstantBuildRequest {
    pub owner: InternedId,
    pub kinds: u8,
}

/// One due per-step charge proposed by production for the house credit owner
/// to evaluate against that house's available funds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingStepCharge {
    pub holder: FactoryHolder,
    pub owner: InternedId,
    pub category: ProductionCategory,
    pub charge: i32,
}

/// Outcome reported back by the house credit owner for a [`PendingStepCharge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPayment {
    /// The house had sufficient available funds and spent `charge`.
    Paid,
    /// The house exists but could not cover `charge`; no credits were spent.
    InsufficientFunds,
    /// The owning house no longer exists; leave the factory untouched.
    MissingHouse,
}

/// A factory product that reached final stage during the sweep and is now held
/// for lifecycle delivery or placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletedFactoryProduct {
    pub holder: FactoryHolder,
    pub owner: InternedId,
    pub category: ProductionCategory,
    pub type_id: InternedId,
    pub entity_id: Option<u64>,
}

/// Summary emitted when a [`ProductionFrameSweep`] finishes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProductionSweepSummary {
    pub stepped: usize,
    pub stalled: usize,
    pub completed: Vec<CompletedFactoryProduct>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SweepStage {
    Cadence {
        order_idx: usize,
    },
    Immediate {
        req_idx: usize,
        order_idx: usize,
        steps_taken: u16,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ActiveProposal {
    holder: FactoryHolder,
    charge: i32,
    is_instant: bool,
    settle_only: bool,
}

/// Deterministic cursor driving one production frame sweep across all factories
/// in strict construction order, followed by any instant-build requests.
///
/// Production owns queue order, cadence timers, charge math, stall/rewind, and
/// completion transitions; houses remain the sole owner of credits; lifecycle
/// places finished objects.
pub struct ProductionFrameSweep<'a> {
    production: &'a mut ProductionState,
    frame: u32,
    order: Vec<FactoryHolder>,
    instant_requests: Vec<InstantBuildRequest>,
    stage: SweepStage,
    pending: Option<ActiveProposal>,
    summary: ProductionSweepSummary,
}

impl<'a> ProductionFrameSweep<'a> {
    pub(crate) fn new(
        production: &'a mut ProductionState,
        frame: u32,
        instant_requests: &[InstantBuildRequest],
    ) -> Self {
        let order: Vec<FactoryHolder> = production
            .factories()
            .holders_insertion_ordered()
            .map(|(holder, _)| holder)
            .collect();
        let stage = if order.is_empty() {
            SweepStage::Done
        } else {
            SweepStage::Cadence { order_idx: 0 }
        };
        Self {
            production,
            frame,
            order,
            instant_requests: instant_requests.to_vec(),
            stage,
            pending: None,
            summary: ProductionSweepSummary::default(),
        }
    }

    /// Return the next due charge step for the house credit owner to resolve,
    /// or `None` once the cadence and instant-build phases are complete.
    pub fn next_due_step(&mut self) -> Option<PendingStepCharge> {
        debug_assert!(
            self.pending.is_none(),
            "previous pending production step must be resolved before advancing"
        );
        loop {
            match self.stage {
                SweepStage::Cadence { order_idx } => {
                    if order_idx >= self.order.len() {
                        self.stage = if self.instant_requests.is_empty() {
                            SweepStage::Done
                        } else {
                            SweepStage::Immediate {
                                req_idx: 0,
                                order_idx: 0,
                                steps_taken: 0,
                            }
                        };
                        continue;
                    }
                    let holder = self.order[order_idx];
                    self.stage = SweepStage::Cadence {
                        order_idx: order_idx + 1,
                    };
                    let Some(factory) = self.production.factories().factory(holder) else {
                        continue;
                    };
                    let Some(charge) = factory.due_cadence_charge(self.frame) else {
                        continue;
                    };
                    let owner = factory.owner();
                    let category = factory.category();
                    self.pending = Some(ActiveProposal {
                        holder,
                        charge,
                        is_instant: false,
                        settle_only: false,
                    });
                    return Some(PendingStepCharge {
                        holder,
                        owner,
                        category,
                        charge,
                    });
                }
                SweepStage::Immediate {
                    req_idx,
                    order_idx,
                    steps_taken,
                } => {
                    if req_idx >= self.instant_requests.len() {
                        self.stage = SweepStage::Done;
                        continue;
                    }
                    if order_idx >= self.order.len() {
                        self.stage = SweepStage::Immediate {
                            req_idx: req_idx + 1,
                            order_idx: 0,
                            steps_taken: 0,
                        };
                        continue;
                    }
                    let request = self.instant_requests[req_idx];
                    let holder = self.order[order_idx];
                    let Some(factory) = self.production.factories().factory(holder) else {
                        self.stage = SweepStage::Immediate {
                            req_idx,
                            order_idx: order_idx + 1,
                            steps_taken: 0,
                        };
                        continue;
                    };
                    if factory.owner() != request.owner
                        || factory.object().is_none()
                        || factory.suspended()
                        || request.kinds & factory_kind_bit(factory.category()) == 0
                        || steps_taken >= PRODUCTION_STEPS
                    {
                        self.stage = SweepStage::Immediate {
                            req_idx,
                            order_idx: order_idx + 1,
                            steps_taken: 0,
                        };
                        continue;
                    }
                    let (charge, settle_only) = match factory.next_step_charge() {
                        Some(charge) => (charge, false),
                        None => (0, true),
                    };
                    let owner = factory.owner();
                    let category = factory.category();
                    self.stage = SweepStage::Immediate {
                        req_idx,
                        order_idx: if settle_only { order_idx + 1 } else { order_idx },
                        steps_taken: if settle_only { 0 } else { steps_taken + 1 },
                    };
                    self.pending = Some(ActiveProposal {
                        holder,
                        charge,
                        is_instant: true,
                        settle_only,
                    });
                    return Some(PendingStepCharge {
                        holder,
                        owner,
                        category,
                        charge,
                    });
                }
                SweepStage::Done => return None,
            }
        }
    }

    /// Apply the house credit owner's decision for the most recent
    /// [`Self::next_due_step`] proposal.
    pub fn resolve_step(&mut self, payment: StepPayment) -> StepOutcome {
        let Some(proposal) = self.pending.take() else {
            return StepOutcome::Idle;
        };
        if matches!(payment, StepPayment::MissingHouse) {
            if proposal.is_instant
                && !proposal.settle_only
                && let SweepStage::Immediate {
                    req_idx, order_idx, ..
                } = self.stage
            {
                self.stage = SweepStage::Immediate {
                    req_idx,
                    order_idx: order_idx + 1,
                    steps_taken: 0,
                };
            }
            return StepOutcome::Idle;
        }
        if proposal.settle_only {
            self.production
                .edit_factories()
                .settle_completed_timer(proposal.holder, self.frame);
            return StepOutcome::Idle;
        }
        let paid = matches!(payment, StepPayment::Paid);
        let outcome = if proposal.is_instant {
            self.production.edit_factories().resolve_instant_step(
                proposal.holder,
                self.frame,
                proposal.charge,
                paid,
            )
        } else {
            self.production.edit_factories().resolve_cadence_step(
                proposal.holder,
                self.frame,
                proposal.charge,
                paid,
            )
        };
        match outcome {
            StepOutcome::Stepped => self.summary.stepped += 1,
            StepOutcome::Stalled => {
                self.summary.stalled += 1;
                if proposal.is_instant
                    && let SweepStage::Immediate {
                        req_idx, order_idx, ..
                    } = self.stage
                {
                    self.stage = SweepStage::Immediate {
                        req_idx,
                        order_idx: order_idx + 1,
                        steps_taken: 0,
                    };
                }
            }
            StepOutcome::Completed => {
                if let Some(factory) = self.production.factories().factory(proposal.holder)
                    && let Some(object) = factory.object()
                {
                    self.summary.completed.push(CompletedFactoryProduct {
                        holder: proposal.holder,
                        owner: factory.owner(),
                        category: factory.category(),
                        type_id: object.type_id,
                        entity_id: object.entity_id,
                    });
                }
                if proposal.is_instant
                    && let SweepStage::Immediate {
                        req_idx, order_idx, ..
                    } = self.stage
                {
                    self.stage = SweepStage::Immediate {
                        req_idx,
                        order_idx: order_idx + 1,
                        steps_taken: 0,
                    };
                }
            }
            StepOutcome::Idle => {}
        }
        outcome
    }

    /// Consume the completed sweep and return its summary.
    pub fn finish(self) -> ProductionSweepSummary {
        self.summary
    }
}

/// Simple standalone credit wallet used by focused production tests and
/// headless harnesses outside the full `Houses` store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CreditWallet {
    credits: i32,
    spent: i32,
}

impl CreditWallet {
    pub const fn new(credits: i32) -> Self {
        Self { credits, spent: 0 }
    }

    pub const fn with_spent(credits: i32, spent: i32) -> Self {
        Self { credits, spent }
    }

    pub const fn credits(&self) -> i32 {
        self.credits
    }

    pub const fn spent_credits(&self) -> i32 {
        self.spent
    }

    pub const fn available_money(&self) -> i32 {
        self.credits
    }

    pub fn spend_money(&mut self, amount: i32) {
        let taken = if amount <= self.credits {
            self.credits = self.credits.wrapping_sub(amount);
            amount
        } else {
            std::mem::take(&mut self.credits)
        };
        self.spent = self.spent.wrapping_add(taken);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl super::factory::CreditWalletTest for CreditWallet {
    fn available_money(&self) -> i32 {
        self.available_money()
    }

    fn spend_money(&mut self, amount: i32) {
        self.spend_money(amount);
    }
}

/// Category ordering when a factory building change triggers queue revalidation.
/// Under Ares rules, updating `Building` checks `Defense` first and schedules
/// `Building` behind any follow-up work `Defense` produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueUpdateCategories {
    pub first: ProductionCategory,
    pub deferred_second: Option<ProductionCategory>,
}

impl QueueUpdateCategories {
    pub const fn for_update(ares_form: bool, category: ProductionCategory) -> Self {
        if ares_form && matches!(category, ProductionCategory::Building) {
            Self {
                first: ProductionCategory::Defense,
                deferred_second: Some(ProductionCategory::Building),
            }
        } else {
            Self {
                first: category,
                deferred_second: None,
            }
        }
    }
}

/// World-resolved eligibility of a factory's currently active head during
/// queue revalidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveFactoryEligibility {
    /// No active product is held in the slot.
    NoActiveObject,
    /// No factory building (even offline) can build the held product.
    LostAllFactories,
    /// At least one factory exists, but none are currently online.
    OfflineOnly,
    /// An online factory exists; carries resume inputs if auto-resume fires.
    Online {
        resume_time_to_build: i32,
        available_money: i32,
    },
}

/// Follow-up work produced by [`ProductionState::apply_queue_update`] for the
/// world lifecycle layer to settle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueUpdateDecision {
    /// All state updates completed in-place; no lifecycle follow-up needed.
    NoFollowUps,
    /// The active product lost its factory and must be refunded/destroyed,
    /// followed by promoting the remaining queue tail.
    AbandonActive(AbandonedObject),
    /// The slot held no active object after pruning; pop and begin the next
    /// queued type via lifecycle construction.
    StartNextQueued(InternedId),
}

/// One factory slot whose build rate must be recomputed on a power or rule
/// change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactoryRateTarget {
    pub holder: FactoryHolder,
    pub single_factory_speed: bool,
    pub held_object: Option<PendingObject>,
}

/// One completed build published during a local strip scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishedCompletion {
    pub visit: ProductionFactoryVisit,
    pub type_id: InternedId,
    pub entity_id: Option<u64>,
    pub first_completion: bool,
}

/// One build-type entry gathered for a house's tech-tree strip recheck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripRecheckCandidate {
    pub category: ProductionCategory,
    pub type_id: InternedId,
    pub active_in_own_factory: bool,
    pub has_kind_factory: bool,
}

/// A finished building held in an independent per-factory slot whose completion
/// notice has just been claimed once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyPerFactoryBuilding {
    pub holder: FactoryHolder,
    pub owner: InternedId,
    pub category: ProductionCategory,
    pub type_id: InternedId,
    pub entity_id: Option<u64>,
}

/// A finished mobile product held in an independent per-factory slot ready for
/// exit through its producing building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyPerFactoryMobile {
    pub holder: FactoryHolder,
    pub building_id: u64,
    pub owner: InternedId,
    pub category: ProductionCategory,
    pub type_id: InternedId,
    pub entity_id: u64,
}

/// Compute total build time in frames from resolved `TimeToBuildInputs`,
/// applying stock or Ares math and the Q16.16 module build-time modifier.
pub fn compute_time_to_build(
    inputs: &TimeToBuildInputs,
    ares_form: bool,
    ares_ext: &ProductionTypeRules,
    module_factor: i64,
) -> i32 {
    let time = if ares_form {
        ares_time_to_build(inputs, ares_ext)
    } else {
        time_to_build(inputs)
    };
    if module_factor == 1 << 16 {
        time
    } else {
        ((i128::from(time) * i128::from(module_factor)) >> 16)
            .clamp(0, i128::from(i32::MAX)) as i32
    }
}

impl ProductionState {
    /// Start one deterministic frame sweep across all factories in construction
    /// order, followed by `instant_requests`.
    pub fn begin_frame_sweep(
        &mut self,
        frame: u32,
        instant_requests: &[InstantBuildRequest],
    ) -> ProductionFrameSweep<'_> {
        ProductionFrameSweep::new(self, frame, instant_requests)
    }

    /// Drive a full frame sweep against a map of standalone [`CreditWallet`]s.
    pub fn step_with_wallets(
        &mut self,
        wallets: &mut BTreeMap<InternedId, CreditWallet>,
        frame: u32,
        instant_requests: &[InstantBuildRequest],
    ) -> ProductionSweepSummary {
        let mut sweep = self.begin_frame_sweep(frame, instant_requests);
        while let Some(due) = sweep.next_due_step() {
            let payment = match wallets.get_mut(&due.owner) {
                None => StepPayment::MissingHouse,
                Some(wallet) if wallet.available_money() >= due.charge => {
                    wallet.spend_money(due.charge);
                    StepPayment::Paid
                }
                Some(_) => StepPayment::InsufficientFunds,
            };
            sweep.resolve_step(payment);
        }
        sweep.finish()
    }

    /// Snapshot queued types for `(owner, category)` in FIFO order so world
    /// eligibility checks can decide which indices lost their factory.
    pub fn queued_types(&self, owner: InternedId, category: ProductionCategory) -> Vec<InternedId> {
        self.factories()
            .view(owner, category)
            .map(|factory| factory.queue.iter().map(|entry| entry.type_id).collect())
            .unwrap_or_default()
    }

    /// Active held type in `(owner, category)`, if any.
    pub fn active_type(&self, owner: InternedId, category: ProductionCategory) -> Option<InternedId> {
        self.factories()
            .view(owner, category)
            .and_then(|factory| factory.object.map(|object| object.type_id))
    }

    /// Whether `(owner, category)` is system-suspended and eligible for
    /// automatic resume once an online factory returns.
    pub fn automatic_resume_pending(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> bool {
        self.factories().automatic_resume_pending(owner, category)
    }

    /// Execute the queue revalidation state machine for `(owner, category)`:
    /// 1. Remove `lost_queued_indices_desc` (highest index first).
    /// 2. Handle the active head based on `active_eligibility`:
    ///    - `LostAllFactories`: emit `AbandonActive` or pop `StartNextQueued`.
    ///    - `OfflineOnly`: system-suspend (preserves auto-resume eligibility).
    ///    - `Online`: auto-resume if system-suspended.
    /// 3. Delete the factory if both active object and queue are now empty.
    pub fn apply_queue_update(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        frame: u32,
        lost_queued_indices_desc: &[usize],
        active_eligibility: ActiveFactoryEligibility,
    ) -> QueueUpdateDecision {
        for &index in lost_queued_indices_desc {
            self.edit_factories().remove_queued(owner, category, index);
        }
        match active_eligibility {
            ActiveFactoryEligibility::NoActiveObject => {}
            ActiveFactoryEligibility::LostAllFactories => {
                if let Some(abandoned) = self
                    .factories()
                    .pending_abandonment(FactoryHolder::House(owner, category))
                {
                    return QueueUpdateDecision::AbandonActive(abandoned);
                }
                if let Some(next_type) = self.edit_factories().start_next_queued(owner, category) {
                    return QueueUpdateDecision::StartNextQueued(next_type);
                }
            }
            ActiveFactoryEligibility::OfflineOnly => {
                self.edit_factories().suspend(owner, category, frame, false);
            }
            ActiveFactoryEligibility::Online {
                resume_time_to_build,
                available_money,
            } => {
                if self.factories().automatic_resume_pending(owner, category) {
                    self.edit_factories().resume(
                        FactoryHolder::House(owner, category),
                        resume_time_to_build,
                        frame,
                        false,
                        available_money,
                    );
                }
            }
        }
        if self
            .factories()
            .view(owner, category)
            .is_some_and(|factory| factory.object.is_none() && factory.queue.is_empty())
        {
            self.delete_factory(FactoryHolder::House(owner, category));
        }
        QueueUpdateDecision::NoFollowUps
    }

    /// Collect all factories owned by `owner` in construction order for a
    /// power or rule-change build-rate refresh.
    pub fn rate_refresh_targets(&self, owner: InternedId) -> Vec<FactoryRateTarget> {
        self.factories()
            .holders_insertion_ordered()
            .filter(|(_, factory)| factory.owner() == owner)
            .map(|(holder, factory)| FactoryRateTarget {
                holder,
                single_factory_speed: matches!(holder, FactoryHolder::PlayerBuilding(..)),
                held_object: factory.object().cloned(),
            })
            .collect()
    }

    /// Apply recomputed total build durations to each factory's step rate
    /// without resetting armed cadence timers or suspension flags.
    pub fn apply_rate_refresh(&mut self, rates: &[(FactoryHolder, i32)]) {
        let mut factories = self.edit_factories();
        for &(holder, time_to_build) in rates {
            factories.update_build_rate(holder, time_to_build);
        }
    }

    /// Visit the local strip's retained factory links in strip order, consuming
    /// each changed-and-complete latch and claiming once-only completion
    /// accounting. Returns plain records for lifecycle/command publication.
    pub fn collect_published_completions(
        &mut self,
        owner: InternedId,
        visits: &[ProductionFactoryVisit],
    ) -> Vec<PublishedCompletion> {
        let mut out = Vec::new();
        for &visit in visits {
            if !self.edit_factories().take_changed_complete(owner, visit) {
                continue;
            }
            let Some((type_id, entity_id)) = self
                .factories()
                .view(owner, visit.category)
                .and_then(|view| view.object.map(|object| (object.type_id, object.entity_id)))
            else {
                continue;
            };
            let first_completion = self
                .edit_factories()
                .account_completed_object_once(owner, visit.category);
            out.push(PublishedCompletion {
                visit,
                type_id,
                entity_id,
                first_completion,
            });
        }
        out
    }

    /// Gather all build types currently tracked for `owner` (house queues, plus
    /// per-factory slots and waiting demands when `per_factory_queues` is active)
    /// in deterministic order for tech-tree recheck cancellation planning.
    pub fn plan_strip_recheck(
        &self,
        owner: InternedId,
        per_factory_queues: bool,
    ) -> Vec<StripRecheckCandidate> {
        let mut candidates = Vec::new();
        for (category, types) in self.factories().house_build_types(owner) {
            let active = self
                .factories()
                .active_object(owner, category)
                .map(|(type_id, ..)| type_id);
            let kind = match category {
                ProductionCategory::Defense => ProductionCategory::Building,
                other => other,
            };
            let has_kind_factory = self.factories().view(owner, kind).is_some();
            for type_id in types {
                candidates.push(StripRecheckCandidate {
                    category,
                    type_id,
                    active_in_own_factory: active == Some(type_id),
                    has_kind_factory,
                });
            }
        }
        if per_factory_queues {
            let mut types: Vec<(ProductionCategory, InternedId)> = Vec::new();
            let slots = self
                .factories()
                .holders_insertion_ordered()
                .filter_map(|(holder, factory)| match holder {
                    FactoryHolder::PlayerBuilding(_, category) if factory.owner() == owner => {
                        factory.object().map(|object| (category, object.type_id))
                    }
                    _ => None,
                });
            let waiting = self
                .demands()
                .iter()
                .filter(|demand| demand.owner() == owner)
                .map(|demand| (demand.category(), demand.type_id()));
            for entry in slots.chain(waiting) {
                if !types.contains(&entry) {
                    types.push(entry);
                }
            }
            for (category, type_id) in types {
                candidates.push(StripRecheckCandidate {
                    category,
                    type_id,
                    active_in_own_factory: false,
                    has_kind_factory: true,
                });
            }
        }
        candidates
    }

    /// Claim once-only completion notification for every completed structure
    /// held in a `PlayerBuilding` slot, in construction order.
    pub fn take_completed_per_factory_buildings(&mut self) -> Vec<ReadyPerFactoryBuilding> {
        let ready: Vec<ReadyPerFactoryBuilding> = self
            .factories()
            .holders_insertion_ordered()
            .filter_map(|(holder, factory)| {
                let FactoryHolder::PlayerBuilding(_, category) = holder else {
                    return None;
                };
                if !matches!(
                    category,
                    ProductionCategory::Building | ProductionCategory::Defense
                ) || factory.progress() < PRODUCTION_STEPS
                {
                    return None;
                }
                let obj = factory.object()?;
                if obj.completion_accounted {
                    return None;
                }
                Some(ReadyPerFactoryBuilding {
                    holder,
                    owner: factory.owner(),
                    category,
                    type_id: obj.type_id,
                    entity_id: obj.entity_id,
                })
            })
            .collect();
        let mut claimed = Vec::with_capacity(ready.len());
        for item in ready {
            if self
                .edit_factories()
                .account_completed_holder_once(item.holder)
            {
                claimed.push(item);
            }
        }
        claimed
    }

    /// List every completed mobile unit held in a `PlayerBuilding` slot ready
    /// for delivery through its producing building, in construction order.
    pub fn completed_per_factory_mobiles(&self) -> Vec<ReadyPerFactoryMobile> {
        self.factories()
            .holders_insertion_ordered()
            .filter_map(|(holder, factory)| {
                let FactoryHolder::PlayerBuilding(building_id, category) = holder else {
                    return None;
                };
                if matches!(
                    category,
                    ProductionCategory::Building | ProductionCategory::Defense
                ) || factory.progress() < PRODUCTION_STEPS
                {
                    return None;
                }
                let obj = factory.object()?;
                let entity_id = obj.entity_id?;
                Some(ReadyPerFactoryMobile {
                    holder,
                    building_id,
                    owner: factory.owner(),
                    category,
                    type_id: obj.type_id,
                    entity_id,
                })
            })
            .collect()
    }
}

#[cfg(all(test, tests_sim_production_core))]
mod tests {
    use super::*;
    use crate::sim::production::demand::Demand;
    use crate::sim::production::factory::{ALL_FACTORY_KINDS, EnqueueOutcome};

    /// Arm a house factory with a constructed entity ID and resume it at a known
    /// build duration so every step runs on a predictable cadence.
    fn arm_and_resume(
        production: &mut ProductionState,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        entity_id: u64,
        cost: i32,
        time_to_build: i32,
        frame: u32,
        available_money: i32,
    ) {
        let holder = FactoryHolder::House(owner, category);
        let outcome =
            production.enqueue(owner, category, type_id, cost, i32::MAX, false, false);
        assert_eq!(outcome, EnqueueOutcome::Started);
        assert_eq!(
            production
                .edit_factories()
                .link_active_entity(holder, entity_id, cost),
            Some(entity_id)
        );
        assert!(production.edit_factories().resume(
            holder,
            time_to_build,
            frame,
            false,
            available_money,
        ));
    }

    #[test]
    fn competing_factories_for_last_credits_preserve_priority_and_roundtrip_continuation() {
        let owner = InternedId::from_index(1);
        let tank_type = InternedId::from_index(10);
        let rifle_type = InternedId::from_index(11);

        let mut live = ProductionState::default();
        // Start Vehicle first (insertion_seq = 1), then Infantry (insertion_seq = 2).
        // Each step costs 10 credits on Vehicle (540 total -> 10/step for steps 1..53,
        // final balance drained at step 53 -> 10 on steps 1..52, 20 on step 53;
        // for 530 credits: 530/53 = 10 per step cleanly across all 53 paid steps!).
        // Build time 54 -> step_rate = 1 frame/step.
        arm_and_resume(
            &mut live,
            owner,
            ProductionCategory::Vehicle,
            tank_type,
            1001,
            530,
            54,
            0,
            5_000,
        );
        arm_and_resume(
            &mut live,
            owner,
            ProductionCategory::Infantry,
            rifle_type,
            1002,
            530,
            54,
            0,
            5_000,
        );

        let mut live_wallets = BTreeMap::from([(owner, CreditWallet::new(5_000))]);
        // Advance 52 frames so both factories sit at progress 52 with 10 credits
        // remaining in balance (one paid step away from 53, then free completion at 54).
        for frame in 1..=52 {
            let summary = live.step_with_wallets(&mut live_wallets, frame, &[]);
            assert_eq!(summary.stepped, 2, "frame {frame}");
            assert_eq!(summary.stalled, 0, "frame {frame}");
            assert!(summary.completed.is_empty(), "frame {frame}");
        }
        assert_eq!(
            live.factories()
                .view(owner, ProductionCategory::Vehicle)
                .unwrap()
                .progress,
            52
        );
        assert_eq!(
            live.factories()
                .view(owner, ProductionCategory::Infantry)
                .unwrap()
                .progress,
            52
        );

        // Leave the house with exactly 10 credits — enough for ONLY ONE factory
        // to pay its final 10-credit step!
        live_wallets.insert(owner, CreditWallet::with_spent(10, 1_040));

        // Serialize and reload through the real binary save codec right before
        // the two factories compete for the last credits.
        let saved_bytes =
            crate::util::save_codec::serialize(&live).expect("serialize ProductionState");
        let mut reloaded: ProductionState =
            crate::util::save_codec::deserialize(&saved_bytes).expect("deserialize ProductionState");
        let mut reloaded_wallets = live_wallets.clone();

        // Frame 53: both cadence timers expire. Vehicle (earlier insertion_seq) pays
        // the last 10 credits and advances to 53; Infantry stalls on hold at 52.
        let live_53 = live.step_with_wallets(&mut live_wallets, 53, &[]);
        let reloaded_53 = reloaded.step_with_wallets(&mut reloaded_wallets, 53, &[]);
        assert_eq!(live_53, reloaded_53);
        assert_eq!(live_53.stepped, 1);
        assert_eq!(live_53.stalled, 1);
        assert_eq!(reloaded_wallets[&owner].credits(), 0);
        assert_eq!(reloaded_wallets[&owner].spent_credits(), 1_050);

        // Frame 54: Vehicle takes final stage 54 (0 charge) and completes;
        // Infantry retries its 10-credit step, stalls again, spends nothing.
        let live_54 = live.step_with_wallets(&mut live_wallets, 54, &[]);
        let reloaded_54 = reloaded.step_with_wallets(&mut reloaded_wallets, 54, &[]);
        assert_eq!(live_54, reloaded_54);
        assert_eq!(reloaded_54.completed.len(), 1);
        assert_eq!(reloaded_54.completed[0].category, ProductionCategory::Vehicle);
        assert_eq!(reloaded_54.completed[0].type_id, tank_type);
        assert_eq!(reloaded_54.completed[0].entity_id, Some(1001));
        assert_eq!(reloaded_54.stalled, 1);

        let veh = reloaded
            .factories()
            .view(owner, ProductionCategory::Vehicle)
            .unwrap();
        let inf = reloaded
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        assert_eq!(veh.progress, PRODUCTION_STEPS);
        assert!(veh.complete_object().is_some());
        assert_eq!(inf.progress, 52);
        assert!(inf.on_hold);
        assert!(inf.complete_object().is_none());
        assert_eq!(live.factories(), reloaded.factories());
        assert_eq!(live_wallets, reloaded_wallets);
    }

    #[test]
    fn frame_sweep_skips_missing_house_and_runs_instant_builds_in_order() {
        let present = InternedId::from_index(1);
        let vanished = InternedId::from_index(2);
        let ty = InternedId::from_index(9);

        let mut production = ProductionState::default();
        arm_and_resume(
            &mut production,
            vanished,
            ProductionCategory::Infantry,
            ty,
            2001,
            530,
            108,
            10,
            1_000,
        );
        arm_and_resume(
            &mut production,
            present,
            ProductionCategory::Vehicle,
            ty,
            2002,
            530,
            108,
            10,
            1_000,
        );
        let timer_before = *production
            .factories()
            .factory(FactoryHolder::House(vanished, ProductionCategory::Infantry))
            .unwrap()
            .step_timer();

        // Only `present` exists in the credit map; run instant build for `present`.
        let mut wallets = BTreeMap::from([(present, CreditWallet::new(1_000))]);
        let summary = production.step_with_wallets(
            &mut wallets,
            12,
            &[InstantBuildRequest {
                owner: present,
                kinds: ALL_FACTORY_KINDS,
            }],
        );
        assert_eq!(summary.completed.len(), 1);
        assert_eq!(summary.completed[0].owner, present);
        assert_eq!(wallets[&present].credits(), 470);
        assert_eq!(wallets[&present].spent_credits(), 530);

        // Vanished house factory was not stepped and its timer was not restarted.
        let vanished_factory = production
            .factories()
            .factory(FactoryHolder::House(vanished, ProductionCategory::Infantry))
            .unwrap();
        assert_eq!(vanished_factory.progress(), 0);
        assert_eq!(*vanished_factory.step_timer(), timer_before);
    }

    #[test]
    fn queue_update_prunes_suspends_auto_resumes_and_sequences_ares_categories() {
        assert_eq!(
            QueueUpdateCategories::for_update(true, ProductionCategory::Building),
            QueueUpdateCategories {
                first: ProductionCategory::Defense,
                deferred_second: Some(ProductionCategory::Building),
            }
        );
        assert_eq!(
            QueueUpdateCategories::for_update(false, ProductionCategory::Building),
            QueueUpdateCategories {
                first: ProductionCategory::Building,
                deferred_second: None,
            }
        );

        let owner = InternedId::from_index(3);
        let gi = InternedId::from_index(20);
        let eng = InternedId::from_index(21);
        let mut production = ProductionState::default();
        arm_and_resume(
            &mut production,
            owner,
            ProductionCategory::Infantry,
            gi,
            3001,
            530,
            108,
            0,
            2_000,
        );
        assert_eq!(
            production.enqueue(owner, ProductionCategory::Infantry, eng, 500, 30, false, false),
            EnqueueOutcome::Queued
        );
        assert_eq!(
            production.enqueue(owner, ProductionCategory::Infantry, gi, 200, 30, false, false),
            EnqueueOutcome::Queued
        );

        // Drop index 0 (eng) while factory goes offline -> system-suspended, queue keeps [gi].
        let decision = production.apply_queue_update(
            owner,
            ProductionCategory::Infantry,
            5,
            &[0],
            ActiveFactoryEligibility::OfflineOnly,
        );
        assert_eq!(decision, QueueUpdateDecision::NoFollowUps);
        assert_eq!(production.queued_types(owner, ProductionCategory::Infantry), vec![gi]);
        assert!(production.automatic_resume_pending(owner, ProductionCategory::Infantry));

        // Factory comes back online -> auto-resumes with the new rate.
        let decision = production.apply_queue_update(
            owner,
            ProductionCategory::Infantry,
            9,
            &[],
            ActiveFactoryEligibility::Online {
                resume_time_to_build: 162,
                available_money: 2_000,
            },
        );
        assert_eq!(decision, QueueUpdateDecision::NoFollowUps);
        let view = production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        assert!(view.is_running());
        assert_eq!(view.step_rate_frames(), 3);

        // Losing all factories requests AbandonActive on the held head.
        let decision = production.apply_queue_update(
            owner,
            ProductionCategory::Infantry,
            12,
            &[],
            ActiveFactoryEligibility::LostAllFactories,
        );
        assert!(matches!(
            decision,
            QueueUpdateDecision::AbandonActive(abandoned) if abandoned.entity_id == Some(3001)
        ));
    }

    #[test]
    fn strip_publication_and_demand_queue_scheduling_respect_order_and_scope() {
        let owner = InternedId::from_index(4);
        let ty = InternedId::from_index(30);
        let mut production = ProductionState::default();
        arm_and_resume(
            &mut production,
            owner,
            ProductionCategory::Vehicle,
            ty,
            4001,
            530,
            54,
            0,
            2_000,
        );
        let mut wallets = BTreeMap::from([(owner, CreditWallet::new(2_000))]);
        for frame in 1..=54 {
            production.step_with_wallets(&mut wallets, frame, &[]);
        }
        let visits = production.factories().strip_visits_for_test(owner);
        let published = production.collect_published_completions(owner, &visits);
        assert_eq!(published.len(), 1);
        assert!(published[0].first_completion);
        assert_eq!(published[0].entity_id, Some(4001));
        // Second visit without a new change consumes nothing.
        assert!(
            production
                .collect_published_completions(owner, &visits)
                .is_empty()
        );

        // Per-factory demand queue scope normalization and newest-first cancel.
        let order1 = production.take_enqueue_order();
        production.demand_mut().push(Demand::new(
            owner,
            ProductionCategory::Vehicle,
            ty,
            &[20, 10, 20],
            order1,
        ));
        let order2 = production.take_enqueue_order();
        production.demand_mut().push(Demand::new(
            owner,
            ProductionCategory::Vehicle,
            ty,
            &[10],
            order2,
        ));
        assert_eq!(production.demands()[0].scope(), &[10, 20]);
        assert_eq!(
            production
                .demand_mut()
                .cancel_matching(owner, ty, &[10], false),
            1
        );
        assert_eq!(production.demands().len(), 1);
        assert_eq!(production.demands()[0].enqueue_order(), order1);
    }

    #[test]
    fn compute_time_to_build_preserves_full_i64_module_factor_range_and_ares_mode() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nBuildSpeed=0.5\n[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nCost=1000\n",
        ))
        .expect("rules");
        let obj = rules.object("E1").unwrap();
        let inputs = TimeToBuildInputs {
            cost: obj.cost,
            build_speed: rules.production.build_speed,
            country_multiplier: NativeF32Bits::ONE,
            build_time_multiplier: obj.build_time_multiplier,
            power_output: 100,
            power_drain: 100,
            low_power_penalty: rules.production.low_power_penalty_modifier,
            min_low_power_speed: rules.production.min_low_power_production_speed,
            max_low_power_speed: rules.production.max_low_power_production_speed,
            factory_count: 1,
            multiple_factory: rules.production.multiple_factory,
            wall: false,
            wall_coefficient: NativeF64Bits::ONE,
        };
        let base = compute_time_to_build(&inputs, false, obj.ares_production(), 1 << 16);
        assert_eq!(base, 450);
        // Maximum Wasm module slowdown factor (`32768 << 16 = 2_147_483_648i64`)
        // must scale up smoothly rather than wrapping through i32::MIN to 0.
        let max_factor = 32_768_i64 << 16;
        assert_eq!(
            compute_time_to_build(&inputs, false, obj.ares_production(), max_factor),
            450 * 32_768
        );
        // Ares mode with 2x slowdown factor.
        assert_eq!(
            compute_time_to_build(&inputs, true, obj.ares_production(), 2 << 16),
            900
        );
    }

    #[test]
    fn rate_refresh_recheck_and_per_factory_completion_selectors_work_vertically() {
        let owner = InternedId::from_index(5);
        let yard_id = 500;
        let wf_id = 501;
        let bldg_type = InternedId::from_index(40);
        let tank_type = InternedId::from_index(41);
        let mut production = ProductionState::default();

        // Arm one PlayerBuilding Building slot and one PlayerBuilding Vehicle slot.
        let bldg_holder = FactoryHolder::PlayerBuilding(yard_id, ProductionCategory::Building);
        let veh_holder = FactoryHolder::PlayerBuilding(wf_id, ProductionCategory::Vehicle);
        assert_eq!(
            production.enqueue_at(
                bldg_holder,
                owner,
                ProductionCategory::Building,
                bldg_type,
                530,
                10,
                false,
                true,
            ),
            EnqueueOutcome::Started
        );
        production
            .edit_factories()
            .link_active_entity(bldg_holder, 5001, 530);
        assert!(production
            .edit_factories()
            .resume(bldg_holder, 108, 0, false, 2_000));

        assert_eq!(
            production.enqueue_at(
                veh_holder,
                owner,
                ProductionCategory::Vehicle,
                tank_type,
                530,
                10,
                false,
                true,
            ),
            EnqueueOutcome::Started
        );
        production
            .edit_factories()
            .link_active_entity(veh_holder, 5002, 530);
        assert!(production
            .edit_factories()
            .resume(veh_holder, 108, 0, false, 2_000));

        // Rate refresh targets preserve single-factory flag for PlayerBuilding slots.
        let targets = production.rate_refresh_targets(owner);
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().all(|t| t.single_factory_speed));
        production.apply_rate_refresh(&[(bldg_holder, 162), (veh_holder, 216)]);
        assert_eq!(
            production
                .factories()
                .factory(bldg_holder)
                .unwrap()
                .step_rate_frames(),
            3
        );
        assert_eq!(
            production
                .factories()
                .factory(veh_holder)
                .unwrap()
                .step_rate_frames(),
            4
        );

        // Strip recheck includes per-factory slots when enabled.
        let recheck = production.plan_strip_recheck(owner, true);
        assert_eq!(recheck.len(), 2);

        // Short-wallet instant sweep completes the first build and stalls the second.
        let mut wallets = BTreeMap::from([(owner, CreditWallet::new(550))]);
        let summary = production.step_with_wallets(
            &mut wallets,
            10,
            &[InstantBuildRequest {
                owner,
                kinds: ALL_FACTORY_KINDS,
            }],
        );
        assert_eq!(summary.completed.len(), 1);
        assert_eq!(summary.completed[0].holder, bldg_holder);
        assert!(summary.stalled >= 1);
        assert_eq!(wallets[&owner].credits(), 0);
        assert_eq!(wallets[&owner].spent_credits(), 550);

        // Per-factory building completion claims once.
        let ready_buildings = production.take_completed_per_factory_buildings();
        assert_eq!(ready_buildings.len(), 1);
        assert_eq!(ready_buildings[0].entity_id, Some(5001));
        assert!(production.take_completed_per_factory_buildings().is_empty());

        // Top up credits and finish the mobile build via instant sweep.
        wallets.insert(owner, CreditWallet::new(1_000));
        production.step_with_wallets(
            &mut wallets,
            11,
            &[InstantBuildRequest {
                owner,
                kinds: ALL_FACTORY_KINDS,
            }],
        );
        let ready_mobiles = production.completed_per_factory_mobiles();
        assert_eq!(ready_mobiles.len(), 1);
        assert_eq!(ready_mobiles[0].building_id, wf_id);
        assert_eq!(ready_mobiles[0].entity_id, 5002);
    }
}
