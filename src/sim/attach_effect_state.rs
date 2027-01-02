//! State that `attach_effect` owns.

use crate::rules::attach_effect::ExpireWeaponCondition;
use crate::rules::attach_effect::{AttachEffectType, AttachedAnimFlag};
use crate::sim::attach_effect::stats_state::PhobosStatMultipliers;
use crate::sim::attach_effect::update_state::DiscardFacts;
use crate::sim::entity_store::EntityStore;

/// The two live multipliers `RefreshDuration` folds into a duration
/// (`AttachEffectClass.cpp:528..555`): the invoker's
/// `GetCurrentFirepowerMultiplier` and the target's
/// `GetCurrentArmorMultiplier`. `1.0` is the no-source/no-effect case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttachEffectDurationFactors {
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
    type_index: usize,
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
    /// The effect's index in the AttachEffect catalog.
    pub fn type_index(&self) -> usize {
        self.type_index
    }

    /// The instance holds `anim`.
    pub fn hold_anim(&mut self, anim: u64) {
        self.anim = Some(anim);
    }

    /// The held animation leaves the instance.
    pub fn take_anim(&mut self) -> Option<u64> {
        self.anim.take()
    }

    /// The instance's attacher.
    pub fn source(&self) -> Option<AttachSource> {
        self.source
    }

    /// The armor multiplier's delay timer.
    pub fn armor_multiplier_timer(&self) -> crate::sim::timer::CdTimer {
        self.armor_multiplier_timer
    }

    /// The reflected damage's delay timer.
    pub fn reflect_damage_timer(&self) -> crate::sim::timer::CdTimer {
        self.reflect_damage_timer
    }

    /// The armor multiplier waits `delay` frames from `frame`.
    pub fn start_armor_timer(&mut self, frame: i32, delay: i32) {
        self.armor_multiplier_timer.start(frame, delay);
    }

    /// The reflected damage waits `delay` frames from `frame`.
    pub fn start_reflect_timer(&mut self, frame: i32, delay: i32) {
        self.reflect_damage_timer.start(frame, delay);
    }

    /// `DiscardOn=Firing`: one more shot; `limit` of them discard it.
    pub fn count_firing(&mut self, limit: i32) {
        self.firing_count += 1;
        if self.firing_count >= limit {
            self.should_be_discarded = true;
        }
    }

    /// `DiscardOn=ReceivedDamage`: one more hit; `limit` of them discard it.
    pub fn count_received_damage(&mut self, limit: i32) {
        self.received_damage_count += 1;
        if self.received_damage_count >= limit {
            self.should_be_discarded = true;
        }
    }

    /// An event discards the instance.
    pub fn mark_discarded(&mut self) {
        self.should_be_discarded = true;
    }

    /// `LastSequenceCheck`: the sequence the frame checked.
    pub fn check_sequence(
        &mut self,
        sequence: Option<crate::rules::animation_sequence::SequenceKind>,
    ) {
        self.last_sequence_check = sequence;
    }

    /// `AttachEffectClass`'s constructor: the duration starts at the override
    /// when present, otherwise the type's, and nothing is active yet.
    pub fn new(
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

    /// The constructor's `HasInitialized` with no initial delay
    /// (`AttachEffectClass.cpp:58`): the effect works at once, before its
    /// first `AI()` frame. `false` when it waits or already works.
    pub fn initialize_undelayed(&mut self) -> bool {
        if self.initial_delay > 0 || self.has_initialized {
            return false;
        }
        self.has_initialized = true;
        true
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
    /// then takes the invoker's firepower and the target's armor factors,
    /// each floored at zero. A negative duration stays: the effect is permanent.
    pub fn refresh(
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
        if effect.duration_apply_firepower_mult
            && duration > 0
            && self.source.and_then(|source| source.invoker).is_some()
        {
            duration = scale_i32(duration, factors.firepower).max(0);
        }
        if effect.duration_apply_armor_mult_on_target && duration > 0 {
            duration = divide_i32(duration, factors.armor).max(0);
        }
        self.remaining = duration;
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
    /// its delays to clear; a terminal one is active past its initial delay
    /// while its duration runs, and a negative duration never ends. Residual:
    /// Phobos waits for `HasInitialized`, one frame after the delay runs out.
    pub fn active_ignoring_power(&self, self_owned: bool) -> bool {
        if self_owned || self.delay >= 0 {
            self.initial_delay <= 0
                && self.current_delay == 0
                && self.has_initialized
                && !self.should_refresh
        } else {
            self.initial_delay <= 0 && self.remaining != 0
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

    pub fn clear_discarded(&mut self) {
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
    pub fn tick(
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
/// name, the invoker that owns the shot, and the firing house. For a shot
/// whose invoker is gone, `invoker` is `None` and `house` is the retained
/// `InvokerHouse`; a live `UseInvokerAsOwner` invoker contributes its
/// current owner as the firing house.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachEffectWeaponShot {
    pub weapon: String,
    pub invoker: Option<u64>,
    /// The firing house the shot carries (`InvokerHouse`, the live invoker's
    /// current owner, or the effect owner's house for an owner shot).
    pub house: Option<crate::sim::intern::InternedId>,
}

impl AttachEffectInstance {
    /// The stored invoker and its current owner while the invoker entity
    /// still exists; `None` falls back to `InvokerHouse` with no invoker.
    fn live_invoker_owner(
        &self,
        entities: &EntityStore,
    ) -> Option<(u64, crate::sim::intern::InternedId)> {
        let invoker = self.source?.invoker?;
        entities
            .get(invoker)
            .map(|entity| (invoker, entity.owner()))
    }

    /// `AttachEffectClass::AddExpireWeaponParams` (`AttachEffectClass.cpp:1345`):
    /// the weapon this instance fires for `condition`, if it does. `owner` and
    /// `owner_house` are the effect's techno, used unless the shot takes the
    /// invoker. `active_count` is `GetAttachedEffectCumulativeCount` at the
    /// call site: the expiring instance is already inactive, so only the
    /// others count, while a discarded one still counts itself.
    pub fn expire_weapon_shot(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
        active_count: i32,
        ignore_cumulative_count_check: bool,
        entities: &EntityStore,
    ) -> Option<AttachEffectWeaponShot> {
        if effect.cumulative
            && effect.expire_weapon_cumulative_only_once
            && (ignore_cumulative_count_check || active_count >= 1)
        {
            return None;
        }
        self.expire_weapon_shot_identity(effect, condition, owner, owner_house, entities)
    }

    /// The weapon and identity `AddExpireWeaponParams` gives a shot under
    /// `condition`, before any cumulative-count gate. The death trigger applies
    /// its own once-per-type gate (`TechnoClass_ReceiveDamage_AttachEffectExpireWeapon`).
    /// `UseInvokerAsOwner` uses the live invoker's current owner; when that
    /// invoker is gone it falls back to null invoker + `InvokerHouse`.
    pub fn expire_weapon_shot_identity(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
        entities: &EntityStore,
    ) -> Option<AttachEffectWeaponShot> {
        let weapon = effect.expire_weapon.as_ref()?;
        if !effect.expire_weapon_trigger_on.contains(condition) {
            return None;
        }
        if effect.expire_weapon_use_invoker_as_owner {
            let (invoker, house) = match self.live_invoker_owner(entities) {
                Some((invoker, house)) => (Some(invoker), Some(house)),
                None => (None, self.source.and_then(|source| source.invoker_house)),
            };
            return Some(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker,
                house,
            });
        }
        Some(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: Some(owner),
            house: Some(owner_house),
        })
    }

    /// `TechnoExt::ApplyRevengeWeapon`'s per-effect candidates, in Phobos
    /// priority order. `UseInvokerAsOwner` first offers the live invoker and
    /// its current owner, then the retained `InvokerHouse` with a null
    /// invoker; the caller applies `AffectsHouse` in this order.
    pub fn revenge_weapon_shots(
        &self,
        effect: &AttachEffectType,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
        entities: &EntityStore,
    ) -> Vec<AttachEffectWeaponShot> {
        let Some(weapon) = effect.revenge_weapon.as_ref() else {
            return Vec::new();
        };
        if !effect.revenge_weapon_use_invoker_as_owner {
            return vec![AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: Some(owner),
                house: Some(owner_house),
            }];
        }
        let mut shots = Vec::with_capacity(2);
        if let Some((invoker, house)) = self.live_invoker_owner(entities) {
            shots.push(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: Some(invoker),
                house: Some(house),
            });
        }
        shots.push(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: None,
            house: self.source.and_then(|source| source.invoker_house),
        });
        shots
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
    pub fn matches(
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
    /// The number of instances.
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    /// The instance at `index`.
    pub fn instance_mut(&mut self, index: usize) -> Option<&mut AttachEffectInstance> {
        self.instances.get_mut(index)
    }

    /// Every instance, in attach order.
    pub fn instances_mut(&mut self) -> impl Iterator<Item = &mut AttachEffectInstance> {
        self.instances.iter_mut()
    }

    /// The instance at `index` leaves the list.
    pub fn remove(&mut self, index: usize) -> AttachEffectInstance {
        self.instances.remove(index)
    }

    pub const fn empty() -> Self {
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
    pub fn attach(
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
    pub fn tick_all(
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
pub fn paired(list: &[i32], index: usize, default: i32) -> i32 {
    list.get(index)
        .or_else(|| list.last())
        .copied()
        .unwrap_or(default)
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

pub fn cpp_i32(value: f64) -> i32 {
    if value.is_nan() || value < f64::from(i32::MIN) || value >= 2_147_483_648.0 {
        i32::MIN
    } else {
        value.trunc() as i32
    }
}

impl AttachEffectList {
    /// The active effects with their catalog entries, in attach order.
    pub fn active_effects<'a>(
        &'a self,
        effects: &'a [AttachEffectType],
    ) -> impl Iterator<Item = (&'a AttachEffectInstance, &'a AttachEffectType)> {
        self.instances
            .iter()
            .filter(|instance| instance.is_active(instance.is_self_owned()))
            .filter_map(|instance| {
                effects
                    .get(instance.type_index)
                    .map(|effect| (instance, effect))
            })
    }

    /// `RecalculateStatMultipliers`'s full pass over the active effects: the
    /// four products, the four flags and the three derived "has" flags.
    pub fn stat_multipliers(&self, effects: &[AttachEffectType]) -> PhobosStatMultipliers {
        let mut stats = PhobosStatMultipliers::default();
        for (_, effect) in self.active_effects(effects) {
            stats.firepower *= effect.firepower_multiplier;
            stats.speed *= effect.speed_multiplier;
            stats.rof *= effect.rof_multiplier;
            if effect.restricted_armor_multiplier() {
                stats.has_restricted_armor = true;
            } else {
                stats.armor *= effect.armor_multiplier;
            }
            stats.cloakable |= effect.cloakable;
            stats.force_decloak |= effect.force_decloak;
            stats.disable_weapons |= effect.disable_weapons;
            stats.unkillable |= effect.unkillable;
            stats.has_range_modifier |=
                effect.weapon_range_multiplier != 1.0 || effect.weapon_range_extra_range != 0.0;
            stats.has_crit_modifiers |= effect.has_crit_modifiers();
        }
        stats
    }

    /// `TechnoExt::ExtData::GetAttachedEffectCumulativeCount` with no source
    /// filtering: how many active instances of `type_index` the techno carries.
    pub fn active_count(&self, type_index: usize) -> i32 {
        self.instances
            .iter()
            .filter(|instance| instance.type_index == type_index)
            .filter(|instance| instance.is_active(instance.is_self_owned()))
            .count() as i32
    }

    /// `AttachEffectTypeClass::HasGroups(groups, false)` over the catalog: the
    /// type indices of every type carrying at least one listed group, in
    /// catalog order. Phobos' `GetTypesFromGroups` returns a set of pointers;
    /// VERA keeps the catalog order for determinism.
    pub fn types_with_groups(
        effect_count: usize,
        groups: &[String],
        effects: &[AttachEffectType],
    ) -> Vec<usize> {
        (0..effect_count)
            .filter(|&index| {
                effects.get(index).is_some_and(|effect| {
                    effect.groups.iter().any(|group| {
                        groups
                            .iter()
                            .any(|required| group.eq_ignore_ascii_case(required))
                    })
                })
            })
            .collect()
    }

    /// `TechnoExt::ExtData::HasAttachedEffects` (`Body.cpp:484`): every entry
    /// of `types` needs an active instance when `require_all`, any one when it
    /// does not. A cumulative entry counts through
    /// [`Self::active_count`] and is bounded by the paired counts; a plain
    /// entry matches its first active instance. `ignore_same_source` drops
    /// instances attached by the same invoker and warhead, `same_source_only`
    /// keeps only those, and `house_allowed` filters the instance's invoker
    /// house.
    pub fn has_attached_effects(
        &self,
        types: &[usize],
        require_all: bool,
        ignore_same_source: bool,
        same_source_only: bool,
        invoker: Option<u64>,
        warhead: Option<&str>,
        effects: &[AttachEffectType],
        interner: &crate::sim::intern::StringInterner,
        min_counts: &[i32],
        max_counts: &[i32],
        house_allowed: impl Fn(bool, Option<crate::sim::intern::InternedId>) -> bool,
    ) -> bool {
        let check_source = ignore_same_source && invoker.is_some() && warhead.is_some();
        let check_same_source = same_source_only && invoker.is_some() && warhead.is_some();
        let min_size = min_counts.len();
        let max_size = max_counts.len();
        let mut found_count = 0usize;
        let mut type_counter = 1usize;

        for &type_index in types {
            let Some(effect) = effects.get(type_index) else {
                continue;
            };
            if effect.cumulative {
                let count: i32 = self
                    .instances
                    .iter()
                    .filter(|instance| instance.type_index == type_index)
                    .filter(|instance| instance.is_active(instance.is_self_owned()))
                    .filter(|instance| {
                        !(check_source
                            && instance
                                .source
                                .is_some_and(|source| source.matches(invoker, warhead, interner)))
                    })
                    .filter(|instance| {
                        !(check_same_source
                            && !instance
                                .source
                                .is_some_and(|source| source.matches(invoker, warhead, interner)))
                    })
                    .filter(|instance| {
                        house_allowed(
                            instance.is_self_owned(),
                            instance.source.and_then(|source| source.invoker_house),
                        )
                    })
                    .count() as i32;
                let mut matched = count > 0;
                if matched && min_size > 0 {
                    if count < paired(min_counts, type_counter - 1, -1) {
                        matched = false;
                    }
                }
                if matched && max_size > 0 {
                    if count > paired(max_counts, type_counter - 1, -1) {
                        matched = false;
                    }
                }
                if matched {
                    if !require_all {
                        return true;
                    }
                    found_count += 1;
                }
            } else {
                for instance in &self.instances {
                    if instance.type_index != type_index
                        || !instance.is_active(instance.is_self_owned())
                    {
                        continue;
                    }
                    if check_source
                        && instance
                            .source
                            .is_some_and(|source| source.matches(invoker, warhead, interner))
                    {
                        continue;
                    }
                    if check_same_source
                        && !instance
                            .source
                            .is_some_and(|source| source.matches(invoker, warhead, interner))
                    {
                        continue;
                    }
                    if !house_allowed(
                        instance.is_self_owned(),
                        instance.source.and_then(|source| source.invoker_house),
                    ) {
                        continue;
                    }
                    if !require_all {
                        return true;
                    }
                    found_count += 1;
                    break;
                }
            }
            if require_all && found_count < type_counter {
                return false;
            }
            type_counter += 1;
        }

        require_all && found_count == types.len()
    }

    /// `TechnoExt::ExtData::HasAttachedEffects` with `requireAll=false`: any
    /// list entry with an active instance matches. `require_anims` adds the
    /// effect's own guard: a type that declares an animation only matches
    /// while that instance holds one.
    pub fn has_active_type(
        &self,
        names: &[String],
        effects: &[AttachEffectType],
        require_anims: bool,
    ) -> bool {
        self.instances.iter().any(|instance| {
            let Some(effect) = effects.get(instance.type_index) else {
                return false;
            };
            instance.is_active(instance.is_self_owned())
                && (!require_anims || !effect.has_animation() || instance.anim.is_some())
                && names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&effect.name))
        })
    }

    /// `UpdateConditionalAnimDrawingLogic`'s draw offset for the animation of
    /// `instance`: every rule whose `RequiredTypes` is empty or matches at
    /// least one attached effect adds its offset, so the rules accumulate
    /// rather than the last one winning.
    pub fn draw_offset(&self, instance: usize, effects: &[AttachEffectType]) -> [i32; 2] {
        let Some(instance) = self.instances.get(instance) else {
            return [0, 0];
        };
        let Some(effect) = effects.get(instance.type_index) else {
            return [0, 0];
        };
        let mut offset = [0, 0];
        for rule in &effect.animation_draw_offsets {
            if rule.required_types.is_empty()
                || self.has_active_type(&rule.required_types, effects, true)
            {
                offset[0] += rule.offset[0];
                offset[1] += rule.offset[1];
            }
        }
        offset
    }
}

impl AttachEffectInstance {
    /// `ShouldBeDiscardedNow`: the event flag or any continuous condition the
    /// type lists. RESIDUAL: `Drain` waits on a victim-side drain owner.
    pub fn should_be_discarded_now(
        &self,
        effect: &AttachEffectType,
        facts: &DiscardFacts,
        globals: &crate::rules::attach_effect::AttachEffectGlobals,
    ) -> bool {
        use crate::rules::attach_effect::DiscardOn;
        if self.should_be_discarded {
            return true;
        }
        let flags = effect.discard_on;
        if flags.is_none() {
            return false;
        }
        if facts.is_foot {
            let by_destination = effect
                .discard_move_based_on_destination
                .unwrap_or(globals.discard_move_based_on_destination);
            let moving = if by_destination {
                facts.is_moving
            } else {
                facts.is_really_moving
            };
            if moving {
                if flags.contains(DiscardOn::MOVE) {
                    return true;
                }
            } else if effect
                .discard_consider_harvesting_as_stationary
                .unwrap_or(globals.discard_consider_harvesting_as_stationary)
            {
                if flags.contains(DiscardOn::STATIONARY) {
                    return true;
                }
            } else if facts.harvesting {
                if flags.contains(DiscardOn::HARVESTING) {
                    return true;
                }
            } else if facts.mission_harvest_on_tiberium {
                // The intermediate state that is about to start harvesting is
                // neither harvesting nor stationary this frame.
                return false;
            } else if flags.contains(DiscardOn::STATIONARY) {
                return true;
            }
        }
        if facts.is_building && facts.selling {
            if facts.undeploying {
                if flags.contains(DiscardOn::UNDEPLOYING) {
                    return true;
                }
            } else if flags.contains(DiscardOn::SELLING) {
                return true;
            }
        }
        if facts.draining && flags.contains(DiscardOn::DRAIN) {
            return true;
        }
        if flags.contains(DiscardOn::AMMO) {
            let min = effect.discard_ammo_minimum;
            let max = effect.discard_ammo_maximum;
            if (min < 0 || facts.ammo >= min) && (max < 0 || facts.ammo <= max) {
                return true;
            }
        }
        if flags.contains(DiscardOn::HEALTH)
            && crate::sim::combat::combat_state::health_in_threshold(
                facts.health,
                facts.strength,
                effect.discard_health_above,
                effect.discard_health_below,
            )
        {
            return true;
        }
        if flags.contains(DiscardOn::LAND_TYPE) && !effect.discard_land_types.is_empty() {
            if let Some(land) = facts.land_type {
                if effect
                    .discard_land_types
                    .iter()
                    .any(|token| token.eq_ignore_ascii_case(land.section_name()))
                {
                    return true;
                }
            }
        }
        if flags.contains(DiscardOn::MISSION) {
            // A human-controlled owner uses `DiscardOn.Missions`; an AI uses
            // `DiscardOn.AIMissions` when it is set.
            let missions = if facts.owner_human {
                &effect.discard_missions
            } else {
                effect
                    .discard_ai_missions
                    .as_ref()
                    .unwrap_or(&effect.discard_missions)
            };
            if let Some(mission) = facts.mission {
                if missions
                    .iter()
                    .any(|name| mission.ini_section().eq_ignore_ascii_case(name))
                {
                    return true;
                }
            }
        }
        if flags.contains(DiscardOn::SEQUENCE) && !effect.discard_sequences.is_empty() {
            if let Some(current) = facts.sequence {
                let matches = |kind| {
                    effect.discard_sequences.iter().any(|token| {
                        crate::rules::animation_sequence::SequenceKind::from_native_name(token)
                            == Some(kind)
                    })
                };
                let immediate = effect
                    .discard_sequences_immediate
                    .unwrap_or(globals.discard_sequences_immediate);
                if immediate {
                    if matches(current) {
                        return true;
                    }
                } else if let Some(last) = self.last_sequence_check
                    && last != current
                    && matches(last)
                {
                    return true;
                }
            }
        }
        if flags.contains(DiscardOn::IN_RANGE) || flags.contains(DiscardOn::OUT_OF_RANGE) {
            if let Some((distance, weapon_range)) = facts.target {
                let range = effect
                    .discard_range_override
                    .map_or(weapon_range, |cells| cpp_i32(cells * 256.0));
                if (flags.contains(DiscardOn::IN_RANGE) && distance <= range)
                    || (flags.contains(DiscardOn::OUT_OF_RANGE) && distance >= range)
                {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AttachEffectInstance {
    /// `InitialDelays=`' value for this instance.
    pub fn initial_delay(&self) -> i32 {
        self.initial_delay
    }

    /// Whether an event discarded the instance.
    pub fn should_be_discarded(&self) -> bool {
        self.should_be_discarded
    }

    /// Install a fixture's discard counters.
    pub fn set_counts_for_test(&mut self, firing: i32, received_damage: i32) {
        self.firing_count = firing;
        self.received_damage_count = received_damage;
    }

    /// Install a fixture's recreation delay.
    pub fn set_recreation_delay_for_test(&mut self, delay: i32) {
        self.recreation_delay = delay;
    }

    /// Install a fixture's attacher.
    pub fn set_source_for_test(&mut self, source: Option<AttachSource>) {
        self.source = source;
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
pub fn range_modifier_source<'a>(
    entity: &'a crate::sim::game_entity_state::GameEntity,
    entities: Option<&'a crate::sim::entity_store::EntityStore>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> &'a crate::sim::game_entity_state::GameEntity {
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

const WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS: i32 = -512;

/// Phobos `TechnoExt::HasAdditionalAbility(AdditionalAbility::Range)` and
/// `TypeExtData->VeteranRange.Get(RulesExt::Global()->VeteranRange)`
/// (`Ext/Techno/Body.cpp:178..194`, `Ext/WeaponType/Body.cpp:406..430`): a
/// veteran needs `RANGE` in `VeteranAbilities`, an elite in either tier; a
/// rookie has none. The multiplier is floored at zero before
/// `GeneralUtils::SafeMultiply` (`Utilities/GeneralUtils.cpp:321`).
pub fn veteran_range_multiplier(
    entity: &crate::sim::game_entity_state::GameEntity,
    obj: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<f64> {
    if !rules.phobos() {
        return None;
    }
    let rank = entity.veterancy.rank_kind();
    let has_range = match rank {
        crate::sim::combat::VeterancyRank::Rookie => false,
        crate::sim::combat::VeterancyRank::Veteran => obj
            .phobos_abilities()
            .has(crate::rules::phobos_crit::PhobosAbilityFlags::RANGE, false),
        crate::sim::combat::VeterancyRank::Elite => obj
            .phobos_abilities()
            .has(crate::rules::phobos_crit::PhobosAbilityFlags::RANGE, true),
    };
    has_range.then(|| {
        obj.veteran_range()
            .unwrap_or_else(|| f64::from_bits(rules.phobos_globals.veteran_range.bits()))
            .max(0.0)
    })
}

/// Phobos `WeaponTypeExt::GetRangeWithModifiers` (`Ext/WeaponType/Body.cpp:424..468`):
/// resolves the open-topped range source, applies VERA's crate upgrades, then
/// a veteran/elite `VeteranRange` multiplier when the source has the `RANGE`
/// rank ability, then the crate, AttachEffect, WASM-module and transport
/// modifiers in [`range_with_attach_effects`]'s order. `-512` stays the early
/// always-in-range sentinel.
pub fn range_with_modifiers(
    entity: &crate::sim::game_entity_state::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
    entities: Option<&crate::sim::entity_store::EntityStore>,
    interner: &crate::sim::intern::StringInterner,
) -> i32 {
    if range == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return range;
    }
    let source = range_modifier_source(entity, entities, rules, interner);
    let veteran = if rules.phobos() {
        interner
            .object_type(source.type_ref(), rules)
            .and_then(|obj| veteran_range_multiplier(source, obj, rules))
    } else {
        None
    };
    range_with_attach_effects_impl(source, weapon, range, rules, veteran)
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
    entity: &crate::sim::game_entity_state::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    range_with_attach_effects_impl(entity, weapon, range, rules, None)
}

fn range_with_attach_effects_impl(
    entity: &crate::sim::game_entity_state::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
    veteran_range: Option<f64>,
) -> i32 {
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
    let range = match veteran_range {
        Some(multiplier) => safe_multiply(range, multiplier.max(0.0)),
        None => range,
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
    // RangeMultiplier)` after the stock value, independent of Phobos. The
    // floor keeps what they take away clear of the always-in-range sentinel.
    if rules.kratos() && !entity.kratos_attach_effects().is_empty() {
        let stats = entity.kratos_ae_stats();
        if stats.range_multiplier != 1.0 || stats.range_cell != 0.0 {
            let cell = (stats.range_cell * 256.0) as i32;
            let changed = (f64::from(range.wrapping_add(cell)) * stats.range_multiplier) as i32;
            range = changed.max(0);
        }
    }
    range
}
