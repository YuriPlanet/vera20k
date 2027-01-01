//! The GameEntity methods of `game_entity::attach_effect`.

use super::GameEntity;
use crate::sim::game_entity::attach_effect_state::AttachedEffect;
use crate::sim::game_entity::attach_effect_state::AttachedStats;
use crate::util::native_x87::NativeF64Bits;
use std::hash::{Hash, Hasher};

impl GameEntity {
    pub fn attached_stats_from_entries(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Result<AttachedStats, &'static str> {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        //100460A0: Ext+80/+90 are permanent crate baselines. Firepower
        //10046176..180 spills binary64 after EACH ordered entry; Foot speed
        //1004618F remains on the x87 stack until the final580 store. Native
        //values: rules_oracle/ares_attach_firepower and ares_attach_speed.
        let mut firepower = self.seldom.crate_multipliers.crate_firepower();
        let mut speed = X::load_f64(self.foot_speed.crate_multiplier());
        let mut armor = self.seldom.crate_multipliers.crate_armor();
        let mut cloak = false;
        let mut rof = NativeF64Bits::ONE;
        for entry in self.seldom.ares.attach_effects.entries() {
            let settings = entry
                .origin()
                .settings(rules, interner)
                .ok_or("attachment descriptor is absent from restored rules")?;
            firepower = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.firepower_multiplier()),
                X::load_f64(firepower),
            ));
            // Ares TechnoExt::RecalculateStats @10046192..10046199:
            // each ordered ArmorMultiplier multiplies Ext+88's aggregate,
            // spilling binary64 before the next entry; final Techno+158
            // is consumed by stock ReceiveDamage @701939 and EstimateDamage.
            armor = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.armor_multiplier()),
                X::load_f64(armor),
            ));
            // Installed Ares RecalculateStats10046184..1004618B:
            // descriptor+28, with a binary64 spill after each ordered factor.
            rof = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.rof_multiplier()),
                X::load_f64(rof),
            ));
            if self.category().is_foot() {
                speed = X::mul(speed, X::load_f64(settings.speed_multiplier()));
            }
            cloak |= settings.cloakable();
        }
        Ok(AttachedStats {
            firepower,
            speed: X::store_f64_masked_chop(speed),
            armor,
            cloak,
            rof,
        })
    }

    /// One100460A0 projection from the canonical attachment vector. Each
    /// scalar's existing owner holds its permanent and committed derived value.
    pub fn recompute_ares_attached_stats(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) {
        let stats = self
            .attached_stats_from_entries(rules, interner)
            .expect("live attachment belongs to the scenario rules");
        self.set_attached_firepower(stats.firepower);
        self.set_attached_armor(stats.armor);
        self.seldom.ares.attached_cloak = stats.cloak;
        // RecalculateStats10046130..10046134 commits Ext+78. The reload
        // consumer samples it on a later GetROF; existing timers stay intact.
        self.seldom.ares.attach_effects.fold_rof(stats.rof);
        if self.category().is_foot() {
            self.set_attached_speed(stats.speed);
        }
    }

    /// Effective `Techno+0x158`, the armor multiplier the receiver's damage
    /// build reads: Ares' derived value while attachments change it, else the
    /// permanent crate baseline.
    pub fn armor_multiplier(&self) -> NativeF64Bits {
        self.seldom
            .ares
            .attached_armor
            .unwrap_or(self.seldom.crate_multipliers.crate_armor())
    }

    /// Effective `Techno+0x160`, read by both FireAt and EstimateDamage.
    pub fn firepower_multiplier(&self) -> NativeF64Bits {
        self.seldom
            .ares
            .attached_firepower
            .unwrap_or(self.seldom.crate_multipliers.crate_firepower())
    }

    /// Live Foot+580, the multiplier GetCurrentSpeed reads. Crate eligibility
    /// reads the permanent baseline (`FootSpeedState::crate_multiplier`).
    pub fn speed_multiplier(&self) -> NativeF64Bits {
        if self.foot_speed.attached()
            && let Some(multiplier) = self.seldom.ares.attached_speed
        {
            return multiplier;
        }
        self.foot_speed.crate_multiplier()
    }

    pub fn set_attached_armor(&mut self, value: NativeF64Bits) {
        self.seldom.ares.attached_armor =
            (value != self.seldom.crate_multipliers.crate_armor()).then_some(value);
    }

    pub fn set_attached_firepower(&mut self, value: NativeF64Bits) {
        self.seldom.ares.attached_firepower =
            (value != self.seldom.crate_multipliers.crate_firepower()).then_some(value);
    }

    /// Whether an Ares attached effect grants the cloak capability.
    pub fn cloak_attached(&self) -> bool {
        self.seldom.ares.attached_cloak
    }

    /// The live cloak capability: an attached effect's, or the permanent one
    /// (the type's seed or a crate's grant).
    pub fn cloak_ability_active(&self, type_seed: bool) -> bool {
        self.seldom.ares.attached_cloak || self.stealth_ability.active(type_seed)
    }

    pub fn set_attached_speed(&mut self, value: NativeF64Bits) {
        let attached = value != self.foot_speed.crate_multiplier();
        self.foot_speed.set_attached(attached);
        self.seldom.ares.attached_speed = attached.then_some(value);
    }

    pub fn attached_rof_multiplier(&self) -> NativeF64Bits {
        self.seldom.ares.attach_effects.rof_multiplier()
    }

    /// On the first temporal update, mark the target for restoration and
    /// return the opted-in animations for retirement in attachment order.
    pub fn take_temporal_effect_anims(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<u64> {
        self.seldom
            .ares
            .attach_effects
            .take_temporal_anims(rules, interner)
    }

    pub fn attached_effect_anims(&self) -> impl Iterator<Item = u64> + '_ {
        self.seldom
            .ares
            .attach_effects
            .entries()
            .iter()
            .filter_map(AttachedEffect::animation)
    }
    /// 10058737..10058745 publishes the replacement Anim on the effect at
    /// `index`, through
    /// [`EntityStore::hold_attached_effect_anim`](crate::sim::entity_store::EntityStore::hold_attached_effect_anim),
    /// returning the Anim it replaced.
    pub fn hold_attached_effect_anim(
        &mut self,
        index: usize,
        anim: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) -> Option<u64> {
        self.seldom.ares.attach_effects.hold_anim(index, anim)
    }
    pub fn attached_effect_anim_expired(&mut self, expired: u64) {
        //10058770 clears the held pointer, without restarting or erasing the effect.
        self.seldom.ares.attach_effects.anim_expired(expired);
    }
    pub fn hash_attach_effects<H: Hasher>(&self, hasher: &mut H) {
        if self.seldom.ares.attach_effects.is_active() {
            b"ares-attach-effects-v1".hash(hasher);
            self.seldom.ares.attach_effects.hash(hasher);
        }
        if self.speed_multiplier() != self.foot_speed.crate_multiplier() {
            b"ares-foot-effective-speed-v1".hash(hasher);
            self.speed_multiplier().hash(hasher);
        }
    }
}
