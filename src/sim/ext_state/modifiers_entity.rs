//! The GameEntity methods of `ext_state::modifiers`.

use super::GameEntity;
use crate::rules::ruleset::RuleSet;
use crate::sim::ext_state::ext_state_state::ModuleSource;
use crate::sim::ext_state::modifiers_state::Immunity;
use crate::sim::ext_state::modifiers_state::ModuleTurret;
use crate::sim::ext_state::modifiers_state::Stat;
use crate::sim::ext_state::modifiers_state::TURRET_FREE;
use crate::sim::ext_state::modifiers_state::stat_phobos;

impl GameEntity {
    /// Active modifiers on this object from `origin` in `group`,
    /// including modifiers whose terms leave the stat unchanged.
    pub fn module_modifier_count(&self, origin: ModuleSource, group: i32) -> usize {
        self.module_terms()
            .and_then(|terms| terms.group_counts().get(&(origin, group)))
            .copied()
            .unwrap_or(0)
    }

    /// `stage` (the Phobos value for `stat`) with this object's module
    /// modifiers applied; `stage` itself when none touches `stat`.
    pub fn with_module_modifiers(&self, stat: Stat, stage: f64) -> f64 {
        self.module_terms()
            .and_then(|terms| terms.applied(stat, stage))
            .unwrap_or(stage)
    }

    /// A flag stage with this object's module modifiers applied.
    pub fn with_module_flag(&self, stat: Stat, phobos: bool) -> bool {
        match self.module_terms() {
            None => phobos,
            Some(terms) => terms
                .applied(stat, if phobos { 1.0 } else { 0.0 })
                .map_or(phobos, |value| value != 0.0),
        }
    }

    /// The firepower stage of FireAt's damage build: Phobos' AttachEffect
    /// product and the module modifiers.
    pub fn effect_firepower_multiplier(&self) -> f64 {
        self.with_module_modifiers(Stat::Firepower, stat_phobos(Stat::Firepower, self))
    }

    /// The speed stage of GetCurrentSpeed: Phobos' AttachEffect product and
    /// the module modifiers.
    pub fn effect_speed_multiplier(&self) -> f64 {
        let speed = self.with_module_modifiers(Stat::Speed, self.phobos_speed_multiplier());
        if self.fuel_starved() {
            speed * 0.25
        } else {
            speed
        }
    }

    /// The module `SpeedMultiplier` alone, 1.0 without one: the factor Fly,
    /// Jumpjet and Rocket movement apply to their type speed, where Phobos'
    /// `0x4DB218` stage does not reach (see the module documentation).
    pub fn module_speed_factor(&self) -> f64 {
        self.with_module_modifiers(Stat::Speed, 1.0)
    }

    /// A type speed in leptons per frame scaled by
    /// [`Self::module_speed_factor`], truncated toward zero: Fly's paid
    /// speed and Rocket's type speed. `speed` itself without a modifier.
    pub fn module_scaled_speed(&self, speed: i32) -> i32 {
        let factor = self.module_speed_factor();
        if factor == 1.0 {
            speed
        } else {
            (f64::from(speed) * factor) as i32
        }
    }

    /// GetROF's `ROF=` factor (`0x006FD0B5`): Phobos' AttachEffect product
    /// and the module modifiers.
    pub fn effect_rof_multiplier(&self) -> f64 {
        self.with_module_modifiers(Stat::Rof, self.phobos_rof_multiplier())
    }

    /// `Cloakable` from the active AttachEffects and the module modifiers.
    pub fn effect_cloakable(&self) -> bool {
        self.with_module_flag(Stat::Cloakable, self.phobos_cloakable())
    }

    /// `ForceDecloak` from the active AttachEffects and the module
    /// modifiers.
    pub fn effect_force_decloak(&self) -> bool {
        self.with_module_flag(Stat::ForceDecloak, self.phobos_force_decloak())
    }

    /// `Unkillable` from the active AttachEffects and the module modifiers.
    pub fn effect_unkillable(&self) -> bool {
        self.with_module_flag(Stat::Unkillable, self.phobos_unkillable())
    }

    /// A module `DisableWeapons` modifier holds.
    pub fn module_weapons_disabled(&self) -> bool {
        self.with_module_flag(Stat::DisableWeapons, false)
    }

    /// The rules index of the weapon a module `PrimaryWeapon` (`slot` 0) or
    /// `SecondaryWeapon` (`slot` 1) puts in the object's own slot.
    #[inline]
    pub fn module_weapon(&self, slot: i32) -> Option<u32> {
        let terms = self.module_terms()?;
        let stat = match slot {
            0 => Stat::PrimaryWeapon,
            1 => Stat::SecondaryWeapon,
            _ => return None,
        };
        terms.stat(stat).replace().map(|index| index as u32)
    }

    /// A module `DisableTargeting` modifier holds.
    pub fn module_targeting_disabled(&self) -> bool {
        self.with_module_flag(Stat::DisableTargeting, false)
    }

    /// Module modifiers leave the object `Selectable`.
    pub fn module_selectable(&self) -> bool {
        self.with_module_flag(Stat::Selectable, true)
    }

    /// A module `IgnoreOrders` modifier holds.
    pub fn module_ignores_orders(&self) -> bool {
        self.with_module_flag(Stat::IgnoreOrders, false)
    }

    /// Module modifiers leave the object `Targetable`.
    pub fn module_targetable(&self) -> bool {
        self.with_module_flag(Stat::Targetable, true)
    }

    /// The module turret terms: the rest direction from the hull's heading
    /// and the widest angle to the hull, both in `FacingClass` units (65536
    /// to the circle). `None` when no modifier touches either.
    pub fn module_turret(&self) -> Option<ModuleTurret> {
        let terms = self.module_terms()?;
        let turret = ModuleTurret {
            rest: terms
                .stat(Stat::TurretIdleFacing)
                .replace()
                .map(|facing| (facing as u16) << 8),
            limit: terms
                .stat(Stat::TurretTurnLimit)
                .replace()
                .filter(|&limit| limit < TURRET_FREE as f64)
                .map(|limit| (limit as u16) << 8),
        };
        (turret != ModuleTurret::default()).then_some(turret)
    }

    /// Whether this object is immune per `bit` of `ImmunityFlags`: `native`,
    /// the gate's own answer, unless a module override sets the mask.
    pub fn module_immune(&self, bit: Immunity, native: bool) -> bool {
        // Kratos `Immune` effects (ImmuneEffect.cpp / TechnoExt immunity hooks)
        // extend the object's own immunity with the folded flags.
        if let Some(immune) = self.kratos_ae_stats().immune.as_ref() {
            let kratos = match bit {
                Immunity::MindControl | Immunity::Berserk => immune.psionics,
                Immunity::Radiation => immune.radiation,
                Immunity::Poison => immune.poison,
                Immunity::Psychic => immune.psionic_weapons,
                Immunity::Chrono => immune.temporal,
                Immunity::Emp => immune.emp,
            };
            if kratos {
                return true;
            }
        }
        match self
            .module_terms()
            .and_then(|terms| terms.stat(Stat::Immunity).replace())
        {
            None => native,
            Some(mask) => ((mask as i64) >> (bit as u32)) & 1 != 0,
        }
    }

    /// The `ImmunityFlags` property: the type's immunities (`object`, this
    /// object's type), with Ares' rank abilities and EMP rules under Ares,
    /// or a module override.
    pub fn immunity_flags(
        &self,
        object: &crate::rules::object_type::ObjectType,
        rules: &RuleSet,
    ) -> i64 {
        let ares = rules.ares();
        let xp = self.veterancy.raw();
        let rank = object.promotion_abilities().filter(|_| ares);
        let mind_control = object.immune_to_psionics
            || rank.is_some_and(|abilities| abilities.psionics_immune(xp));
        let native = [
            (Immunity::MindControl, mind_control),
            (
                Immunity::Radiation,
                object.immune_to_radiation
                    || rank.is_some_and(|abilities| abilities.rad_immune(xp)),
            ),
            (
                Immunity::Poison,
                object.immune_to_poison
                    || rank.is_some_and(|abilities| abilities.poison_immune(xp)),
            ),
            (
                Immunity::Psychic,
                object.immune_to_psionic_weapons
                    || rank.is_some_and(|abilities| abilities.psionic_weapon_immune(xp)),
            ),
            (
                Immunity::Chrono,
                !object.warpable
                    || (rules.ares_form()
                        && object
                            .promotion_abilities()
                            .is_some_and(|abilities| abilities.unwarpable(xp))),
            ),
            (Immunity::Emp, ares && self.ares_emp_immune(object, rules)),
            (
                Immunity::Berserk,
                if ares {
                    object
                        .techno_combat()
                        .combat()
                        .immune_to_berserk(mind_control)
                } else {
                    mind_control
                },
            ),
        ];
        native
            .into_iter()
            .filter(|&(bit, immune)| self.module_immune(bit, immune))
            .fold(0, |mask, (bit, _)| mask | (1 << (bit as u32)))
    }

    /// The module range terms: the multiplier and the extra leptons, or
    /// `None` when no modifier touches either.
    pub fn module_range_terms(&self) -> Option<(f64, i32)> {
        let terms = self.module_terms()?;
        let multiplier = terms.applied(Stat::RangeMultiplier, 1.0);
        let extra = terms.applied(Stat::RangeExtra, 0.0);
        if multiplier.is_none() && extra.is_none() {
            return None;
        }
        Some((
            multiplier.unwrap_or(1.0),
            extra.map_or(0, |extra| extra as i32),
        ))
    }

    /// The module crit terms: the chance multiplier and the extra chance,
    /// or `None` when no modifier touches either.
    pub fn module_crit_terms(&self) -> Option<(f64, f64)> {
        let terms = self.module_terms()?;
        let multiplier = terms.applied(Stat::CritMultiplier, 1.0);
        let extra = terms.applied(Stat::CritExtraChance, 0.0);
        if multiplier.is_none() && extra.is_none() {
            return None;
        }
        Some((multiplier.unwrap_or(1.0), extra.unwrap_or(0.0)))
    }

    /// The module tint (appendix 7.2 `TintColor`, `TintIntensity`): the
    /// most recent colour override as `[R, G, B]` (black without one) and
    /// the summed intensity, 1.0 = full. `None` when no modifier touches
    /// either. The same for every viewer: the draw folds it into the custom
    /// tint beside Phobos' shields and AttachEffects.
    pub fn module_tint(&self) -> Option<([u8; 3], f64)> {
        let terms = self.module_terms()?;
        let color = terms.applied(Stat::TintColor, 0.0);
        let intensity = terms.applied(Stat::TintIntensity, 0.0);
        if color.is_none() && intensity.is_none() {
            return None;
        }
        let rgb = color.map_or(0, |color| color as u32);
        Some((
            [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            intensity.unwrap_or(0.0),
        ))
    }

    /// A wired property's effective value, raw: `fixed` for factors and
    /// amounts, leptons, or 0/1 for a flag.
    pub fn effective_stat(&self, stat: Stat) -> i64 {
        let value = self.with_module_modifiers(stat, stat_phobos(stat, self));
        (value * stat.scale()).round() as i64
    }
}
