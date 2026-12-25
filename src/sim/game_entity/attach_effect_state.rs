//! State that `game_entity::attach_effect` owns.

use crate::sim::intern::InternedId;
use crate::util::native_x87::NativeF64Bits;
use std::hash::Hash;

/// Native instance+0 holds the shared descriptor pointer, belonging either
/// to a Warhead or to a concrete TechnoType (10058ED1 compares its owner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum EffectOrigin {
    Warhead(InternedId),
    TechnoType(crate::rules::object_type::ObjectCategory, InternedId),
}

impl EffectOrigin {
    pub fn settings<'a>(
        self,
        rules: &'a crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Option<&'a crate::rules::ares_warhead::AttachEffectRules> {
        match self {
            Self::Warhead(id) => rules
                .warhead(interner.try_resolve(id)?)
                .and_then(|wh| wh.ares_rules())
                .map(|ext| ext.attach_effect()),
            Self::TechnoType(category, id) => interner
                .object_type_in_category(id, category, rules)
                .and_then(|kind| kind.self_attach_effect()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SelfEffectState {
    Pending(i32),
    // The native +2C counter survives while +31 is Applied/Disabled. A type
    // conversion clears only that flag, exposing the same counter again.
    Applied(i32),
    Disabled(i32),
}

impl Default for SelfEffectState {
    fn default() -> Self {
        // TechnoExt allocation10042CD7: +2C starts INT_MAX. Update10058F9D
        // substitutes the current descriptor's InitialDelay on first use.
        Self::Pending(i32::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachedEffect {
    origin: EffectOrigin,
    animation: Option<u64>,
    remaining: i32,
    source_house: Option<InternedId>,
}

impl AttachedEffect {
    /// The descriptor's owner.
    pub fn origin(&self) -> EffectOrigin {
        self.origin
    }

    /// The held animation.
    pub fn animation(&self) -> Option<u64> {
        self.animation
    }

    /// The frames left.
    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    /// The House whose shot attached it.
    pub fn source_house(&self) -> Option<InternedId> {
        self.source_house
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffects {
    entries: Vec<AttachedEffect>,
    animations_hidden: bool,
    self_effect: SelfEffectState,
    rof_multiplier: NativeF64Bits,
}

impl AttachEffects {
    /// Every effect leaves.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The attached effects, in attachment order.
    pub fn entries(&self) -> &[AttachedEffect] {
        &self.entries
    }

    /// Whether the effects' animations are hidden (cloaked or warped).
    pub fn animations_hidden(&self) -> bool {
        self.animations_hidden
    }

    /// The type's own self-attachment state.
    pub fn self_effect(&self) -> SelfEffectState {
        self.self_effect
    }

    /// RecalculateStats' ROF multiplier (`Ext+0x78`).
    pub fn rof_multiplier(&self) -> NativeF64Bits {
        self.rof_multiplier
    }

    /// Whether anything differs from a fresh object's state.
    pub fn is_active(&self) -> bool {
        !self.entries.is_empty()
            || self.animations_hidden
            || self.self_effect != SelfEffectState::default()
            || self.rof_multiplier != NativeF64Bits::ONE
    }

    /// RecalculateStats10046130..10046134 commits `Ext+0x78`.
    pub fn fold_rof(&mut self, rof: NativeF64Bits) {
        self.rof_multiplier = rof;
    }

    /// A new effect from `origin` with `remaining` frames, attached by
    /// `source_house`. Answers its index.
    pub fn attach(
        &mut self,
        origin: EffectOrigin,
        remaining: i32,
        source_house: Option<InternedId>,
    ) -> usize {
        self.entries.push(AttachedEffect {
            origin,
            animation: None,
            remaining,
            source_house,
        });
        self.entries.len() - 1
    }

    /// A non-cumulative reapplication restarts the effect at `index`.
    pub fn renew(&mut self, index: usize, remaining: i32) {
        self.entries[index].remaining = remaining;
    }

    /// The effect at `index` leaves.
    pub fn detach(&mut self, index: usize) -> AttachedEffect {
        self.entries.remove(index)
    }

    /// 10058737..10058745: the effect at `index` holds `anim`, answering the
    /// one it replaced.
    pub fn hold_anim(&mut self, index: usize, anim: u64) -> Option<u64> {
        self.entries
            .get_mut(index)
            .and_then(|entry| entry.animation.replace(anim))
    }

    /// The effect at `index` lets its animation go.
    pub fn take_anim(&mut self, index: usize) -> Option<u64> {
        self.entries
            .get_mut(index)
            .and_then(|entry| entry.animation.take())
    }

    /// 10058770 clears the held pointer, without restarting or erasing the
    /// effect.
    pub fn anim_expired(&mut self, expired: u64) {
        for entry in &mut self.entries {
            if entry.animation == Some(expired) {
                entry.animation = None;
            }
        }
    }

    /// The first temporal update hides the animations and answers the
    /// opted-in ones for retirement, in attachment order.
    pub fn take_temporal_anims(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<u64> {
        if self.animations_hidden {
            return Vec::new();
        }
        self.animations_hidden = true;
        self.entries
            .iter_mut()
            .filter(|entry| {
                entry
                    .origin
                    .settings(rules, interner)
                    .is_some_and(|settings| settings.temporal_hides_anim())
            })
            .filter_map(|entry| entry.animation.take())
            .collect()
    }

    /// The animations are hidden or shown again.
    pub fn note_hidden(&mut self, hidden: bool) {
        self.animations_hidden = hidden;
    }

    /// Update10058EC0..10058EEF on the effect at `index`: a positive counter
    /// steps down, and the type's own effect (`own_origin`) expires when
    /// `deactivated`; its expiry pends the self-effect for `own_delay`.
    /// None past the end; otherwise whether the effect expired.
    pub fn step(
        &mut self,
        index: usize,
        own_origin: EffectOrigin,
        deactivated: bool,
        own_delay: Option<i32>,
    ) -> Option<bool> {
        let entry = self.entries.get_mut(index)?;
        if entry.remaining > 0 {
            entry.remaining -= 1;
        }
        if entry.origin == own_origin {
            if deactivated {
                entry.remaining = 0;
            }
            if entry.remaining == 0 {
                self.self_effect =
                    SelfEffectState::Pending(own_delay.expect("current self descriptor"));
            }
        }
        Some(entry.remaining == 0)
    }

    /// The self-effect waits `delay` frames.
    pub fn pend_self_effect(&mut self, delay: i32) {
        self.self_effect = SelfEffectState::Pending(delay);
    }

    /// The self-effect is applied, keeping `saved_delay`.
    pub fn apply_self_effect(&mut self, saved_delay: i32) {
        self.self_effect = SelfEffectState::Applied(saved_delay);
    }

    /// The self-effect is disabled, keeping `saved_delay`.
    pub fn disable_self_effect(&mut self, saved_delay: i32) {
        self.self_effect = SelfEffectState::Disabled(saved_delay);
    }

    /// Effects whose descriptor discards on entry leave.
    pub fn discard_on_entry(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) {
        self.entries.retain(|entry| {
            !entry
                .origin
                .settings(rules, interner)
                .is_some_and(|settings| settings.discard_on_entry())
        });
    }

    /// Whether this entity holds neither active Ares attach effects nor a
    /// pending self-effect whose type declares one, so `update_ares_attach_effects`
    /// is a no-op.
    #[inline]
    pub fn is_idle(&self, object: &crate::rules::object_type::ObjectType) -> bool {
        self.entries.is_empty()
            && !(matches!(self.self_effect, SelfEffectState::Pending(_))
                && object.self_attach_effect().is_some())
    }
}

impl Default for AttachEffects {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            animations_hidden: false,
            self_effect: SelfEffectState::default(),
            // Installed Ares TechnoExt constructor10042D98..10042DAC:
            // FLD1; FST qword[Ext+78], independent of crate baselines.
            rof_multiplier: NativeF64Bits::ONE,
        }
    }
}

/// The stat fold of an object's Ares attachments, rebuilt from its entries.
pub struct AttachedStats {
    pub firepower: NativeF64Bits,
    pub speed: NativeF64Bits,
    pub armor: NativeF64Bits,
    pub cloak: bool,
    pub rof: NativeF64Bits,
}
