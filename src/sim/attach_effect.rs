//! One attached AttachEffect instance: its remaining duration and the delays
//! that re-create or end it.
//!
//! Native identity: Phobos `AttachEffectClass`
//! (`src/New/Entity/AttachEffectClass.{h,cpp}`). `AI()` runs one phase per
//! frame in a fixed order: an initial delay, then a pending re-creation delay,
//! then a queued duration refresh, then the duration tick. `RefreshDuration`
//! takes the override, the type's `Duration` and the two duration multipliers.
//!
//! This module owns the timing state and the per-frame AI walk, including the
//! animation each effect shows. Stat multipliers, tint rendering and discard
//! conditions read this state from their own owners.

use crate::rules::attach_effect::ExpireWeaponCondition;
use crate::rules::attach_effect::{AttachEffectType, AttachedAnimFlag};
use crate::rules::phobos_shields::AffectedHouse;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;

mod combat;
mod stats;
mod update;

pub(crate) use combat::apply_unkillable_clamp;
pub(crate) use combat::apply_weapon_attach_effects;
pub(crate) use combat::attach_effect_armor_multiplier;
pub(crate) use combat::weapon_attach_effects_allow;
pub(crate) use stats::PhobosStatMultipliers;
pub(crate) use update::phobos_attach_effects_on_owner_change;
pub(crate) use update::record_phobos_attach_damage;
pub(crate) use update::record_phobos_attach_firing;
pub(crate) use update::{AttachEffectAnimOwners, update_phobos_attach_effects_temporal};

/// The two live multipliers `RefreshDuration` folds into a duration
/// (`AttachEffectClass.cpp:528..555`): the invoker's
/// `GetCurrentFirepowerMultiplier` and the target's
/// `GetCurrentArmorMultiplier`. `1.0` is the no-source/no-effect case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AttachEffectDurationFactors {
    pub firepower: f64,
    pub armor: f64,
}

impl Default for AttachEffectDurationFactors {
    fn default() -> Self {
        Self {
            firepower: 1.0,
            armor: 1.0,
        }
    }
}

/// The duration factors of one instance from its own invoker and the target.
/// The invoker is absent for a self-owned effect, as `Invoker` is null there.
pub(crate) fn attach_effect_duration_factors(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    target_id: u64,
    invoker: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> AttachEffectDurationFactors {
    let armor = entities.get(target_id).map_or(1.0, |target| {
        let target_type = interner.object_type(target.type_ref(), rules);
        let divisors = crate::sim::combat::receiver_divisors(
            target,
            target_type,
            rules,
            interner,
            houses,
            target.phobos_armor_multiplier(),
        );
        // `TechnoExt::GetCurrentArmorMultiplier`: unit * house * the
        // AttachEffect product * the STRONGER rank divisor.
        let mut armor = f64::from_bits(divisors.unit_armor.bits());
        armor *= f64::from(f32::from_bits(divisors.house_type_armor.bits()));
        armor *= divisors.ae_armor;
        if let Some(rank) = divisors.rank_armor {
            armor *= f64::from_bits(rank.bits());
        }
        armor
    });
    let firepower = invoker
        .and_then(|id| entities.get(id))
        .map_or(1.0, |entity| {
            crate::sim::combat::crit::current_firepower_multiplier(
                entities, interner, houses, rules, entity,
            )
        });
    AttachEffectDurationFactors { firepower, armor }
}

/// `AttachEffectClass`'s constructor arguments, as the attach sites supply
/// them (`AEAttachParams`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectParams {
    /// `DurationOverrides`, paired with the attach list; `0` keeps the type's.
    pub duration_override: i32,
    /// `Delays`: re-creation delay after a natural end. Negative means the
    /// effect ends instead of re-creating.
    pub delay: i32,
    /// `InitialDelays`: frames before the effect becomes active.
    pub initial_delay: i32,
    /// `RecreationDelays`: frames after a full removal before re-attaching.
    pub recreation_delay: i32,
}

/// One live instance on a techno.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectInstance {
    /// Catalog index of the type, so the instance survives a rules reload
    /// whose types keep their order.
    pub type_index: usize,
    remaining: i32,
    duration_override: i32,
    delay: i32,
    initial_delay: i32,
    recreation_delay: i32,
    current_delay: i32,
    should_refresh: bool,
    has_initialized: bool,
    /// Who attached it: `IsFromSource` compares this pair.
    source: Option<AttachSource>,
    /// `IsOnline`: only a `Powered` type follows its owner.
    is_online: bool,
    /// `Animation`: the live `AnimClass` showing this effect, owned by the
    /// same tree as the entity so a save restores the pair.
    #[serde(default)]
    anim: Option<u64>,
    /// `ShouldBeDiscarded`: set by the effect's event conditions (a fired
    /// count, received damage, entry, owner change, invoker death).
    #[serde(default)]
    should_be_discarded: bool,
    /// `FiringCount`: shots counted towards `DiscardOn.Firing.Count`.
    #[serde(default)]
    firing_count: i32,
    /// `ReceivedDamageCount`: hits counted towards
    /// `DiscardOn.ReceivedDamage.Count`.
    #[serde(default)]
    received_damage_count: i32,
    /// `LastSequenceCheck`: the infantry art sequence the previous frame
    /// played, for the deferred `DiscardOn.Sequences` form.
    #[serde(default)]
    last_sequence_check: Option<crate::rules::animation_sequence::SequenceKind>,
    /// `ArmorMultiplierTimer`: a real hit that applied a restricted
    /// `ArmorMultiplier` with `.Delay > 0` blocks further rolls until it runs
    /// out (`TechnoHooks.cpp:552`).
    #[serde(default)]
    armor_multiplier_timer: crate::sim::timer::CdTimer,
    /// `ReflectDamageTimer`: a reflection under `.Delay > 0` blocks the next
    /// one until it runs out (`Hooks.ReceiveDamage.cpp:429`).
    #[serde(default)]
    reflect_damage_timer: crate::sim::timer::CdTimer,
}

impl AttachEffectInstance {
    /// `AttachEffectClass`'s constructor: the duration starts at the override
    /// when present, otherwise the type's, and nothing is active yet.
    pub(crate) fn new(
        type_index: usize,
        params: AttachEffectParams,
        effect: &AttachEffectType,
        factors: AttachEffectDurationFactors,
        source: Option<AttachSource>,
    ) -> Self {
        let mut instance = Self {
            type_index,
            remaining: 0,
            duration_override: params.duration_override,
            delay: params.delay,
            initial_delay: params.initial_delay,
            recreation_delay: params.recreation_delay,
            current_delay: 0,
            should_refresh: false,
            has_initialized: false,
            source,
            is_online: true,
            anim: None,
            should_be_discarded: false,
            firing_count: 0,
            received_damage_count: 0,
            last_sequence_check: None,
            armor_multiplier_timer: crate::sim::timer::CdTimer::default(),
            reflect_damage_timer: crate::sim::timer::CdTimer::default(),
        };
        let factors = if effect.duration_apply_armor_mult_on_target
            && !effect.restricted_armor_multiplier()
        {
            // `AttachEffectClass`'s constructor counts the new type's own
            // unrestricted `ArmorMultiplier`; `RefreshDuration` on an existing
            // instance does not, because the target's AE product already holds
            // it then (`AttachEffectClass.cpp:73..86, 542`).
            AttachEffectDurationFactors {
                armor: factors.armor * effect.armor_multiplier,
                ..factors
            }
        } else {
            factors
        };
        instance.refresh(effect, factors, params.duration_override);
        instance
    }

    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    pub fn current_delay(&self) -> i32 {
        self.current_delay
    }

    pub fn should_refresh(&self) -> bool {
        self.should_refresh
    }

    /// `HasInitialized`: the AI reached its first active frame.
    pub fn has_initialized(&self) -> bool {
        self.has_initialized
    }

    /// `IsSelfOwned`: the attach site said the effect belongs to the type
    /// itself (only the type/country list entry does so today); an effect
    /// attached from outside carries its invoker/source pair instead.
    pub fn is_self_owned(&self) -> bool {
        self.source.is_none()
    }

    /// The frame's `AI()` walk reaches the animation check: not in the initial
    /// delay, the re-creation delay or the queued refresh (those return early),
    /// and the effect still has a duration to show.
    pub fn animation_phase(&self) -> bool {
        self.initial_delay <= 0
            && self.has_initialized
            && self.current_delay == 0
            && !self.should_refresh
            && self.remaining != 0
    }

    /// The live animation this effect shows, if one is attached.
    pub fn anim(&self) -> Option<u64> {
        self.anim
    }

    /// `HasExpired()`: a re-creating effect (`Delay >= 0`) never expires; a
    /// terminal one expires once its duration runs out.
    pub fn has_expired(&self) -> bool {
        self.delay < 0 && self.remaining == 0
    }

    /// `ResetIfRecreatable()`: a negative recreation delay refuses the reset.
    /// Otherwise the animation is dropped, the duration cleared and the
    /// re-creation delay armed.
    pub fn reset_if_recreatable(&mut self) -> bool {
        if self.recreation_delay < 0 {
            return false;
        }
        self.remaining = 0;
        self.current_delay = self.recreation_delay;
        self.should_refresh = true;
        true
    }

    /// `RefreshDuration` (`AttachEffectClass.cpp:528..555`): a nonzero
    /// `duration_override` from the reapply wins over the instance's stored
    /// override, which wins over the type's `Duration`; a positive duration
    /// then takes the invoker's firepower and the target's armor factors.
    fn refresh(
        &mut self,
        effect: &AttachEffectType,
        factors: AttachEffectDurationFactors,
        duration_override: i32,
    ) {
        let mut duration = if duration_override != 0 {
            duration_override
        } else if self.duration_override != 0 {
            self.duration_override
        } else {
            effect.duration
        };
        if duration > 0 {
            if effect.duration_apply_firepower_mult
                && self.source.and_then(|source| source.invoker).is_some()
            {
                duration = scale_i32(duration, factors.firepower);
            }
            if effect.duration_apply_armor_mult_on_target {
                duration = divide_i32(duration, factors.armor);
            }
        }
        self.remaining = duration.max(0);
    }

    pub fn is_online(&self) -> bool {
        self.is_online
    }

    /// `OnlineCheck`: a `Powered` type follows its owner's activity (not
    /// deactivated, not under EMP, and for a building power-online); every
    /// other type stays online.
    pub fn online_check(&mut self, effect: &AttachEffectType, owner_active: bool) {
        if effect.powered {
            self.is_online = owner_active;
        }
    }

    /// `IsActiveIgnorePowered()`: a re-creating or self-owned effect waits for
    /// its delays to clear; a terminal one is active while its duration runs.
    fn active_ignoring_power(&self, self_owned: bool) -> bool {
        if self_owned || self.delay >= 0 {
            self.initial_delay <= 0
                && self.current_delay == 0
                && self.has_initialized
                && !self.should_refresh
        } else {
            self.remaining > 0
        }
    }

    /// `IsActive()`.
    pub fn is_active(&self, self_owned: bool) -> bool {
        self.is_online && self.active_ignoring_power(self_owned)
    }

    /// `IsActiveIgnorePowered()`: the delay rules without the power gate.
    pub fn is_active_ignoring_power(&self, self_owned: bool) -> bool {
        self.active_ignoring_power(self_owned)
    }

    /// `ShouldBeDiscarded`: an event condition asked for removal.
    pub fn is_flagged_discarded(&self) -> bool {
        self.should_be_discarded
    }

    pub(crate) fn clear_discarded(&mut self) {
        self.should_be_discarded = false;
    }

    /// `CanShowAnim` with the two flag actions: an offline owner and a temporal
    /// freeze hide, pause or freeze the animation.
    pub fn animation_state(
        &self,
        effect: &AttachEffectType,
        under_temporal: bool,
    ) -> AttachAnimState {
        let mut state = AttachAnimState {
            show: true,
            paused: false,
            temporal: false,
        };
        let mut apply = |action: AttachedAnimFlag| match action {
            AttachedAnimFlag::None => {}
            AttachedAnimFlag::Hides => state.show = false,
            AttachedAnimFlag::Temporal => state.temporal = true,
            AttachedAnimFlag::Paused => state.paused = true,
            AttachedAnimFlag::PausedTemporal => {
                state.paused = true;
                state.temporal = true;
            }
        };
        if effect.powered && !self.is_online {
            apply(effect.animation_offline_action);
        }
        if under_temporal {
            apply(effect.animation_temporal_action);
        }
        state
    }

    /// One `AI()` frame. `discarded` is `ShouldBeDiscardedNow()`: a pending
    /// delay or refresh does not advance while the effect is being discarded.
    /// Returns whether `RefreshDuration` ran this frame.
    pub(crate) fn tick(
        &mut self,
        effect: &AttachEffectType,
        discarded: bool,
        factors: AttachEffectDurationFactors,
    ) -> bool {
        if self.initial_delay > 0 {
            self.initial_delay -= 1;
            return false;
        }
        if !self.has_initialized {
            self.has_initialized = true;
        }
        if self.current_delay > 0 {
            if !discarded {
                self.current_delay -= 1;
                if self.current_delay == 0 {
                    self.should_refresh = true;
                }
            }
            return false;
        }
        if self.should_refresh {
            if !discarded {
                self.refresh(effect, factors, 0);
                self.should_refresh = false;
            }
            return !discarded;
        }
        if self.remaining > 0 {
            self.remaining -= 1;
        }
        if self.remaining != 0 {
            return false;
        }
        // `Duration` reached zero: a negative delay leaves the effect ended.
        if self.delay < 0 {
            return false;
        }
        self.current_delay = self.delay;
        if self.delay > 0 || discarded {
            // A zero delay behind a discard check stays queued instead of
            // refilling this frame, as `AI()`'s shared branch does.
            if self.delay == 0 {
                self.should_refresh = true;
            }
            false
        } else {
            self.refresh(effect, factors, 0);
            true
        }
    }
}

/// One weapon an effect asks the world to fire (`AEWeaponParams`): the weapon
/// name, the invoker that owns the shot, and the house to use when the
/// invoker is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttachEffectWeaponShot {
    pub weapon: String,
    pub invoker: Option<u64>,
    /// The firing house the shot carries (`InvokerHouse`, or the effect
    /// owner's house for an owner shot).
    pub house: Option<crate::sim::intern::InternedId>,
}

impl AttachEffectInstance {
    /// `AttachEffectClass::AddExpireWeaponParams` (`AttachEffectClass.cpp:1345`):
    /// the weapon this instance fires for `condition`, if it does. `owner` and
    /// `owner_house` are the effect's techno, used unless the shot takes the
    /// invoker. `active_count` is `GetAttachedEffectCumulativeCount` at the
    /// call site: the expiring instance is already inactive, so only the
    /// others count, while a discarded one still counts itself.
    pub(crate) fn expire_weapon_shot(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
        active_count: i32,
        ignore_cumulative_count_check: bool,
    ) -> Option<AttachEffectWeaponShot> {
        if effect.cumulative
            && effect.expire_weapon_cumulative_only_once
            && (ignore_cumulative_count_check || active_count >= 1)
        {
            return None;
        }
        self.expire_weapon_shot_identity(effect, condition, owner, owner_house)
    }

    /// The weapon and identity `AddExpireWeaponParams` gives a shot under
    /// `condition`, before any cumulative-count gate. The death trigger applies
    /// its own once-per-type gate (`TechnoClass_ReceiveDamage_AttachEffectExpireWeapon`).
    pub(crate) fn expire_weapon_shot_identity(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
    ) -> Option<AttachEffectWeaponShot> {
        let weapon = effect.expire_weapon.as_ref()?;
        if !effect.expire_weapon_trigger_on.contains(condition) {
            return None;
        }
        if effect.expire_weapon_use_invoker_as_owner {
            return Some(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: self.source.and_then(|source| source.invoker),
                house: self.source.and_then(|source| source.invoker_house),
            });
        }
        Some(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: Some(owner),
            house: Some(owner_house),
        })
    }

    /// `TechnoExt::ApplyRevengeWeapon`'s per-effect arm: the weapon and the
    /// identity of the shot. The house gate belongs to the caller.
    pub(crate) fn revenge_weapon_shot(
        &self,
        effect: &AttachEffectType,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
    ) -> Option<AttachEffectWeaponShot> {
        let weapon = effect.revenge_weapon.as_ref()?;
        if effect.revenge_weapon_use_invoker_as_owner {
            return Some(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: self.source.and_then(|source| source.invoker),
                house: self.source.and_then(|source| source.invoker_house),
            });
        }
        Some(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: Some(owner),
            house: Some(owner_house),
        })
    }
}

/// What the effect's animation should do this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachAnimState {
    pub show: bool,
    pub paused: bool,
    pub temporal: bool,
}

impl Default for AttachAnimState {
    fn default() -> Self {
        Self {
            show: true,
            paused: false,
            temporal: false,
        }
    }
}

/// Who handed the effect over: `IsFromSource` compares both the invoker and
/// the source object, so a warhead and the unit that fired it are distinct.
///
/// `source` is the attaching `AbstractClass`: VERA's attach sites are warheads,
/// so it holds the interned warhead handle (compared by name through the
/// interner); a self-owned attach keeps it empty. `invoker_house` is the
/// `InvokerHouse` the instance retains for a shot whose invoker is gone.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct AttachSource {
    pub invoker: Option<u64>,
    pub source: Option<u64>,
    #[serde(default)]
    pub invoker_house: Option<crate::sim::intern::InternedId>,
}

impl AttachSource {
    /// `AttachEffectClass::IsFromSource(pInvoker, pSource)` compares the two
    /// pointers only; the retained house is not part of it. `warhead` is the
    /// querying weapon's warhead name, resolved against the stored handle.
    pub(crate) fn matches(
        self,
        invoker: Option<u64>,
        warhead: Option<&str>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        if self.invoker != invoker {
            return false;
        }
        match (self.source, warhead) {
            (None, None) => true,
            (Some(source), Some(warhead)) => interner
                .try_resolve(crate::sim::intern::InternedId::from_index(source as u32))
                .is_some_and(|name| name.eq_ignore_ascii_case(warhead)),
            _ => false,
        }
    }
}

/// The attach site's cumulative switches (`AEAttachInfoTypeClass`), separate
/// from the type's own `Cumulative` fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachPolicy {
    /// `AttachEffect.ReplaceLongerDuration`, defaulted from `[General]`.
    pub replace_longer_duration: bool,
    /// `AttachEffect.CumulativeSourceMaxCount`; negative means no cap.
    pub cumulative_source_max_count: i32,
    pub cumulative_refresh_all: bool,
    pub cumulative_refresh_all_on_attach: bool,
    pub cumulative_refresh_same_source_only: bool,
}

impl Default for AttachPolicy {
    /// `CumulativeRefreshSameSourceOnly` defaults to `true` in Phobos; the
    /// source cap is unbounded and the refresh switches are off.
    fn default() -> Self {
        Self {
            replace_longer_duration: false,
            cumulative_source_max_count: -1,
            cumulative_refresh_all: false,
            cumulative_refresh_all_on_attach: false,
            cumulative_refresh_same_source_only: true,
        }
    }
}

/// What one attach attempt did, mirroring `CreateAndAttach` returning a new
/// instance or refreshing existing ones and returning null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachOutcome {
    /// Appended at this index, after these existing instances took a refresh.
    Attached { index: usize, refreshed: Vec<usize> },
    /// Existing instances absorbed the attach; nothing was added.
    Refreshed { indices: Vec<usize> },
}

impl AttachOutcome {
    pub fn attached_index(&self) -> Option<usize> {
        match self {
            Self::Attached { index, .. } => Some(*index),
            Self::Refreshed { .. } => None,
        }
    }

    pub fn refreshed_indices(&self) -> &[usize] {
        match self {
            Self::Attached { refreshed, .. } => refreshed,
            Self::Refreshed { indices } => indices,
        }
    }
}

/// One techno's live effects, in attach order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectList {
    instances: Vec<AttachEffectInstance>,
}

impl crate::util::sparse::SparseDefault for AttachEffectList {
    fn sparse_default() -> &'static Self {
        static EMPTY: AttachEffectList = AttachEffectList::empty();
        &EMPTY
    }
}

impl AttachEffectList {
    pub(crate) const fn empty() -> Self {
        Self {
            instances: Vec::new(),
        }
    }

    pub fn instances(&self) -> &[AttachEffectInstance] {
        &self.instances
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// `CreateAndAttach`'s cumulative decision: a non-cumulative type refreshes
    /// the one existing instance, and a capped cumulative type refreshes the
    /// shortest match (or every match under `CumulativeRefreshAll`) instead of
    /// appending.
    pub(crate) fn attach(
        &mut self,
        type_index: usize,
        params: AttachEffectParams,
        effect: &AttachEffectType,
        policy: AttachPolicy,
        source: Option<AttachSource>,
        factors: &[AttachEffectDurationFactors],
        incoming: AttachEffectDurationFactors,
    ) -> AttachOutcome {
        let duration = if params.duration_override != 0 {
            params.duration_override
        } else {
            effect.duration
        };
        let mut current_type_count = 0i32;
        let mut current_source_count = 0i32;
        let mut shortest: Option<usize> = None;
        let mut matches: Vec<usize> = Vec::new();
        let mut refreshed_on_attach: Vec<usize> = Vec::new();

        for index in 0..self.instances.len() {
            let instance = &self.instances[index];
            if instance.type_index != type_index {
                continue;
            }
            current_type_count += 1;
            if !effect.cumulative {
                let mut refreshed = Vec::new();
                if policy.replace_longer_duration || duration >= instance.remaining {
                    self.instances[index].refresh(
                        effect,
                        factors.get(index).copied().unwrap_or_default(),
                        params.duration_override,
                    );
                    refreshed.push(index);
                }
                return AttachOutcome::Refreshed { indices: refreshed };
            }
            // `IsFromSource(pInvoker, pSource)`: the retained house is no
            // part of the match.
            let same_source = instance.source.map(|held| (held.invoker, held.source))
                == source.map(|incoming| (incoming.invoker, incoming.source));
            if same_source {
                current_source_count += 1;
            }
            if !policy.cumulative_refresh_same_source_only || same_source {
                matches.push(index);
                let shorter =
                    shortest.is_none_or(|best| instance.remaining < self.instances[best].remaining);
                if shorter {
                    shortest = Some(index);
                }
            }
        }

        if effect.cumulative {
            let type_capped = effect.cumulative_max_count >= 0
                && current_type_count >= effect.cumulative_max_count;
            let source_capped = policy.cumulative_source_max_count >= 0
                && current_source_count >= policy.cumulative_source_max_count;
            if type_capped || source_capped {
                let mut refreshed = Vec::new();
                if policy.cumulative_refresh_all {
                    for index in matches.clone() {
                        self.instances[index].refresh(
                            effect,
                            factors.get(index).copied().unwrap_or_default(),
                            params.duration_override,
                        );
                        refreshed.push(index);
                    }
                } else if let Some(index) = shortest
                    && (policy.replace_longer_duration
                        || duration >= self.instances[index].remaining)
                {
                    self.instances[index].refresh(
                        effect,
                        factors.get(index).copied().unwrap_or_default(),
                        params.duration_override,
                    );
                    refreshed.push(index);
                }
                return AttachOutcome::Refreshed { indices: refreshed };
            } else if policy.cumulative_refresh_all && policy.cumulative_refresh_all_on_attach {
                // `CumulativeRefreshAll.OnAttach` refreshes under the cap and
                // still appends the new instance.
                for &index in &matches {
                    self.instances[index].refresh(
                        effect,
                        factors.get(index).copied().unwrap_or_default(),
                        params.duration_override,
                    );
                    refreshed_on_attach.push(index);
                }
            }
        }

        let instance = AttachEffectInstance::new(type_index, params, effect, incoming, source);
        self.instances.push(instance);
        AttachOutcome::Attached {
            index: self.instances.len() - 1,
            refreshed: refreshed_on_attach,
        }
    }

    /// `OnlineCheck` against one owner state, for every instance.
    pub fn online_check_all(&mut self, effects: &[AttachEffectType], owner_active: bool) {
        for index in 0..self.instances.len() {
            let type_index = self.instances[index].type_index;
            let Some(effect) = effects.get(type_index) else {
                continue;
            };
            self.instances[index].online_check(effect, owner_active);
        }
    }

    /// One frame for every instance, in attach order. Returns the indices
    /// whose `RefreshDuration` ran so their animation can follow
    /// `Animation.ResetOnReapply`.
    pub(crate) fn tick_all(
        &mut self,
        effects: &[AttachEffectType],
        factors: &[AttachEffectDurationFactors],
        mut discarded: impl FnMut(usize, &AttachEffectInstance, &AttachEffectType) -> bool,
    ) -> Vec<usize> {
        let mut refreshed = Vec::new();
        for index in 0..self.instances.len() {
            let type_index = self.instances[index].type_index;
            let Some(effect) = effects.get(type_index) else {
                continue;
            };
            let discarded = discarded(index, &self.instances[index], effect);
            if self.instances[index].tick(
                effect,
                discarded,
                factors.get(index).copied().unwrap_or_default(),
            ) {
                refreshed.push(index);
            }
        }
        refreshed
    }
}

/// One value of a paired list: the index's own entry, else the last, else the
/// key's default. Phobos' `ValueableVector` reads extend the same way.
fn paired(list: &[i32], index: usize, default: i32) -> i32 {
    list.get(index)
        .or_else(|| list.last())
        .copied()
        .unwrap_or(default)
}

/// `AttachEffectClass::CreateAndAttach` (`AttachEffectClass.cpp:883..898`)
/// gates every attach site before the cumulative decision: an active Iron
/// Curtain or Force Shield needs the type's matching penetration flag,
/// `AffectsTarget` must admit the target's class, and `AffectTypes` (when
/// non-empty) then `IgnoreTypes` filter the target's type id.
pub fn can_attach_effect(
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    effect: &AttachEffectType,
    frame: u32,
) -> bool {
    if crate::sim::superweapon::invulnerability::is_invulnerable(invulnerability, frame) {
        // `pTarget->ForceShielded ? PenetratesForceShield.Get(PenetratesIronCurtain) : PenetratesIronCurtain`.
        let kind = invulnerability.expect("active invulnerability").kind();
        let penetrates =
            if kind == crate::sim::superweapon::invulnerability::InvulnKind::ForceShield {
                effect.penetrates_force_shield()
            } else {
                effect.penetrates_iron_curtain
            };
        if !penetrates {
            return false;
        }
    }
    if !effect.affects_target.allows(category) {
        return false;
    }
    if !effect.affect_types.is_empty()
        && !effect
            .affect_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&object.id))
    {
        return false;
    }
    !effect
        .ignore_types
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&object.id))
}

/// Phobos attaches a techno type's `AttachEffect.AttachTypes` once when the
/// entity is created, pairing `DurationOverrides`, `Delays`, `InitialDelays`
/// and `RecreationDelays` by index. `source` is the invoking pair when the
/// attachment came from outside (a warhead or weapon); a type's own list has
/// none. Each entry passes [`can_attach_effect`] first, as `CreateAndAttach`
/// does for every attach site.
pub(crate) fn attach_initial_effects(
    list: &mut AttachEffectList,
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    source: Option<AttachSource>,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    attach_named_effects(
        list,
        object.attach_effect_attach_types(),
        object.attach_effect_duration_overrides(),
        object.attach_effect_delays(),
        object.attach_effect_initial_delays(),
        object.attach_effect_recreation_delays(),
        category,
        invulnerability,
        object,
        rules,
        frame,
        source,
        existing_factors,
        incoming,
    )
}

/// The owner country's `AttachEffect.AttachTypes` list, attached to a created
/// techno as the type's own list is: a self-owned effect with no warhead
/// source (`TechnoExt::InitializeAttachEffects`, `Body.Internal.cpp:157`).
pub(crate) fn attach_country_effects(
    list: &mut AttachEffectList,
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    country: &str,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    attach_named_effects(
        list,
        rules.country_attach_effect_types(country),
        rules.country_attach_effect_duration_overrides(country),
        rules.country_attach_effect_delays(country),
        rules.country_attach_effect_initial_delays(country),
        rules.country_attach_effect_recreation_delays(country),
        category,
        invulnerability,
        object,
        rules,
        frame,
        None,
        existing_factors,
        incoming,
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_named_effects(
    list: &mut AttachEffectList,
    names: &[String],
    overrides: &[i32],
    delays: &[i32],
    initial_delays: &[i32],
    recreation_delays: &[i32],
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    source: Option<AttachSource>,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    if !rules.phobos() || names.is_empty() {
        return 0;
    }
    let policy = AttachPolicy {
        replace_longer_duration: rules.attach_effect_globals().replace_longer_duration,
        ..AttachPolicy::default()
    };
    let catalog = rules.attach_effect_types();
    let mut attached = 0;
    let mut factors = existing_factors.to_vec();
    for (index, name) in names.iter().enumerate() {
        let Some(type_index) = catalog.index_of(name) else {
            continue;
        };
        let effect = &catalog.types()[type_index];
        if !can_attach_effect(category, invulnerability, object, effect, frame) {
            continue;
        }
        let params = AttachEffectParams {
            duration_override: paired(overrides, index, 0),
            delay: paired(delays, index, 0),
            initial_delay: paired(initial_delays, index, 0),
            recreation_delay: paired(recreation_delays, index, -1),
        };
        let outcome = list.attach(
            type_index, params, effect, policy, source, &factors, incoming,
        );
        if outcome.attached_index().is_some() {
            attached += 1;
            factors.push(incoming);
        }
    }
    attached
}

/// C++ `static_cast<int>(value * multiplier)` as MSVC compiles it: truncation
/// toward zero, and `i32::MIN` for a NaN or out-of-range product. Phobos
/// performs its integer stat hooks in C++ doubles, so each one crosses this
/// boundary; gamemd's own x87 steps stay with `native_x87`.
pub fn scale_i32(value: i32, multiplier: f64) -> i32 {
    cpp_i32(f64::from(value) * multiplier)
}

/// C++ `static_cast<int>(value / divisor)` (MSVC `cvttsd2si`): the armor
/// divide Phobos' receive hook performs on its own.
pub fn divide_i32(value: i32, divisor: f64) -> i32 {
    cpp_i32(f64::from(value) / divisor)
}

fn cpp_i32(value: f64) -> i32 {
    if value.is_nan() || value < f64::from(i32::MIN) || value >= 2_147_483_648.0 {
        i32::MIN
    } else {
        value.trunc() as i32
    }
}

/// Phobos `GeneralUtils::SafeMultiply(int, double)`: the product clamped to
/// the `int` range, then MSVC's cast. The Wasm module range multiplier uses
/// it in every build.
fn safe_multiply(value: i32, multiplier: f64) -> i32 {
    let product = f64::from(value) * multiplier;
    if product > f64::from(i32::MAX) {
        i32::MAX
    } else if product < f64::from(i32::MIN) {
        i32::MIN
    } else {
        cpp_i32(product)
    }
}

/// Choose whose range effects apply to a shot. An open-topped transport
/// can lend its modifiers while the boarding link survives, including
/// after aircraft unload. Cargo and garrison membership alone never
/// qualify. The type setting overrides the global default.
pub(crate) fn range_modifier_source<'a>(
    entity: &'a crate::sim::game_entity::GameEntity,
    entities: Option<&'a crate::sim::entity_store::EntityStore>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> &'a crate::sim::game_entity::GameEntity {
    if !rules.phobos() {
        return entity;
    }
    let Some(entities) = entities else {
        return entity;
    };
    let Some(transport_id) = entity.passenger_role().transporter() else {
        return entity;
    };
    let Some(transport) = entities.get(transport_id) else {
        return entity;
    };
    let Some(kind) = interner.object_type(transport.type_ref(), rules) else {
        return entity;
    };
    let enabled = kind.open_topped_use_transport_range_modifiers().unwrap_or(
        rules
            .attach_effect_globals()
            .open_topped_use_transport_range_modifiers,
    );
    if enabled && kind.open_topped {
        transport
    } else {
        entity
    }
}

/// Phobos `WeaponTypeExt::GetRangeWithModifiers`'s AttachEffect arm: every
/// active effect whose weapon lists admit `weapon` multiplies the range (in
/// leptons, clamped) and sums its `WeaponRange.ExtraRange`; the summed cells
/// are converted to leptons and added after every multiplier, and the result
/// floors at zero. The `-512` always-in-range sentinel returns before the
/// fold, and a type with nothing to add leaves the range untouched.
/// `entity` is the fold source [`range_modifier_source`] resolved.
///
/// Wasm module `WeaponRangeMultiplier` and `WeaponRangeExtra` modifiers on
/// `entity` (`ext_modules::modifiers`) compose as one more effect for every
/// weapon: their multiplier after the effects' multipliers, their leptons
/// beside the summed extra range, then the same floor. With the Phobos switch
/// off and no modules, the range reads as before.
pub fn range_with_attach_effects(
    entity: &crate::sim::game_entity::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    const WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS: i32 = -512;
    if range == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return range;
    }
    // VERA's Extra Upgrade Crates: the Range crates taken, before the
    // effects; none leaves the range untouched.
    let crates = &entity.seldom.crate_multipliers;
    let range = if range > 0 && crates.has_range() {
        (f64::from(range) * crates.range_factor()).min(f64::from(i32::MAX / 2)) as i32
    } else {
        range
    };
    let module = entity.module_range_terms();
    let mut range = if rules.phobos() && entity.phobos_stat_multipliers().has_range_modifier {
        let effects = rules.attach_effect_types().types();
        let mut range = range;
        let mut extra_range = 0.0;
        for (_, effect) in entity.phobos_attach_effects().active_effects(effects) {
            if !effect.has_range_modifier() {
                continue;
            }
            if !effect.weapon_range_allow_weapons.is_empty()
                && !effect
                    .weapon_range_allow_weapons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            if effect
                .weapon_range_disallow_weapons
                .iter()
                .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            range = safe_multiply(range, effect.weapon_range_multiplier.max(0.0));
            extra_range += effect.weapon_range_extra_range;
        }
        let (range, module_extra) = match module {
            Some((multiplier, extra)) => (safe_multiply(range, multiplier), extra),
            None => (range, 0),
        };
        // `Math::max(range, 0)` (`WeaponType/Body.cpp:467`).
        range
            .wrapping_add(cpp_i32(extra_range * 256.0))
            .wrapping_add(module_extra)
            .max(0)
    } else {
        match module {
            None => range,
            Some((multiplier, extra)) => {
                safe_multiply(range, multiplier).wrapping_add(extra).max(0)
            }
        }
    };
    // Kratos `TechnoClass::In_WeaponRange` / `In_Range` (`0x7012DF`,
    // `0x6F72E3`): `range += (int)(RangeCell * 256); range = (int)(range *
    // RangeMultiplier)` after the stock value, independent of Phobos.
    if rules.kratos() && !entity.kratos_attach_effects().is_empty() {
        let stats = entity.kratos_ae_stats();
        if stats.range_multiplier != 1.0 || stats.range_cell != 0.0 {
            let cell = (stats.range_cell * 256.0) as i32;
            range = (f64::from(range.wrapping_add(cell)) * stats.range_multiplier) as i32;
        }
    }
    range.max(0)
}

/// Phobos `EnumFunctions::CanTargetHouse` with a nullable source: the
/// shared port handles a known source; a hit with none follows the enemy
/// bucket, as the AttachEffect branch has always read it.
fn affects_house(
    flags: AffectedHouse,
    source: Option<crate::sim::intern::InternedId>,
    target: crate::sim::intern::InternedId,
    houses: &crate::sim::houses::Houses,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    let Some(source) = source else {
        return flags.contains(AffectedHouse::ENEMIES);
    };
    crate::sim::combat::can_target_house(flags, source, target, houses, alliances, interner)
}

#[cfg(all(test, tests_sim_a_b))]
mod tests;
