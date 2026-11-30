//! The seven TypeExt rank abilities read by Ares 3.0p1 at 10041260. The retained
//! processing registry owns these flags; individual effects only query them.

use crate::util::native_x87::NativeF32Bits;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PromotionAbilities {
    veteran: [bool; 7],
    elite: [bool; 7],
}

impl PromotionAbilities {
    pub(crate) fn read_pass(
        &mut self,
        section: &crate::rules::ini_parser::IniSection,
        ares_way: bool,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        // Ares 3.0p1 TypeExt1003F15A/1003F170 -> ReadAbilities10041260. An absent or
        // empty ReadString2048 keeps the tier. A nonempty value clears all
        // seven bytes before comma-only tokenization and table lookup.
        // EMP immunity, driver protection and psionics immunity are consumed
        // in either rules mode.
        Self::read_tier(section, "VeteranAbilities", &mut self.veteran, ares_way);
        Self::read_tier(section, "EliteAbilities", &mut self.elite, ares_way);
    }

    fn read_tier(
        section: &crate::rules::ini_parser::IniSection,
        key: &str,
        flags: &mut [bool; 7],
        ares_way: bool,
    ) {
        const NAMES: [&str; 7] = [
            "empimmune",
            "radimmune",
            "protected_driver",
            "unwarpable",
            "poisonimmune",
            "psionicsimmune",
            "psionicweaponimmune",
        ]; // 3.0p1 ability string pointer table 1009DE54.
        if let Some(tokens) = section.read_list(key, 2048) {
            for (index, (flag, name)) in flags.iter_mut().zip(NAMES).enumerate() {
                if ares_way || matches!(index, 0 | 2 | 5) {
                    *flag = tokens.iter().any(|token| token.eq_ignore_ascii_case(name));
                }
            }
        }
    }

    pub(crate) fn emp_immune(&self, rank: u16) -> bool {
        rank >= 100 && self.veteran[0] || rank >= 200 && self.elite[0]
    }

    /// Ares 3.0p1 CanKillDriver10044070..100440AE uses raw binary32 XP.
    /// From two either tier protects, and from one the veteran tier does.
    pub(crate) fn driver_protected(&self, experience: NativeF32Bits) -> bool {
        self.has_at(2, experience)
    }

    pub(crate) fn driver_protection_tiers(&self) -> (bool, bool) {
        (self.veteran[2], self.elite[2])
    }

    /// `PSIONICSIMMUNE` (TypeExt+131/+138) by the same raw-XP test, as
    /// TechnoExt::ApplyPermaMC 10045E30 inlines HasAresAbility.
    pub(crate) fn psionics_immune(&self, experience: NativeF32Bits) -> bool {
        self.has_at(5, experience)
    }

    pub(crate) fn psionics_immunity_tiers(&self) -> (bool, bool) {
        (self.veteran[5], self.elite[5])
    }

    /// `RADIMMUNE` (TypeExt+12D/+134): FootClass_Update_RadImmune
    /// (10049490, hook 0x4DA584) and ReceiveDamage_Abilities (1004A950,
    /// hook 0x701BFE).
    pub(crate) fn rad_immune(&self, experience: NativeF32Bits) -> bool {
        self.has_at(1, experience)
    }

    /// `POISONIMMUNE` (TypeExt+130/+137), ReceiveDamage_Abilities.
    pub(crate) fn poison_immune(&self, experience: NativeF32Bits) -> bool {
        self.has_at(4, experience)
    }

    /// `PSIONICWEAPONIMMUNE` (TypeExt+132/+139), ReceiveDamage_Abilities.
    pub(crate) fn psionic_weapon_immune(&self, experience: NativeF32Bits) -> bool {
        self.has_at(6, experience)
    }

    /// `UNWARPABLE` (TypeExt+12F/+136) by the same raw-XP test, as
    /// TechnoExt::CanWarpTarget 1004F300 inlines HasAresAbility.
    pub(crate) fn unwarpable(&self, experience: NativeF32Bits) -> bool {
        self.has_at(3, experience)
    }

    /// HasAresAbility over the raw binary32 XP: from two either tier, from
    /// one the veteran tier, below one none.
    fn has_at(&self, ability: usize, experience: NativeF32Bits) -> bool {
        let experience = f32::from_bits(experience.bits());
        if experience >= 2.0 {
            self.veteran[ability] || self.elite[ability]
        } else {
            experience >= 1.0 && self.veteran[ability]
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
    use std::sync::Arc;

    #[test]
    fn promotion_abilities_keep_tiers_through_rules_layers_saves_and_hash() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let root = "[VehicleTypes]\n0=TANK\n1=ELITE\n2=RESET\n\
                    [TANK]\nVeteranAbilities=EMPIMMUNE,protected_driver\n\
                    [ELITE]\nEliteAbilities=protected_driver\n\
                    [RESET]\nVeteranAbilities=protected_driver\n";
        let map = IniFile::from_str(
            "[TANK]\nVeteranAbilities=\n[RESET]\nVeteranAbilities=unknown_ability\n",
        );
        let load = |source: &str| {
            let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
                IniFile::from_str(source),
                None,
                IniFile::empty(),
                Arc::new(SoundRegistry::from_ini(&IniFile::empty())),
                Arc::new(EvaRegistry::from_ini(&IniFile::empty())),
            )
            .unwrap();
            let (rules, ..) = owner
                .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &map)
                .unwrap()
                .into_parts();
            (owner, rules)
        };
        let (owner, rules) = load(root);
        let tank = rules.object("TANK").unwrap().promotion_abilities().unwrap();
        let elite = rules
            .object("ELITE")
            .unwrap()
            .promotion_abilities()
            .unwrap();
        assert!(tank.emp_immune(100));
        assert!(!tank.driver_protected(NativeF32Bits::from_bits(0.99f32.to_bits())));
        assert!(tank.driver_protected(NativeF32Bits::ONE));
        let elite_xp = NativeF32Bits::from_bits(2.0f32.to_bits());
        assert!(tank.driver_protected(elite_xp));
        assert!(!elite.driver_protected(NativeF32Bits::ONE));
        assert!(elite.driver_protected(elite_xp));
        assert!(
            !rules
                .object("RESET")
                .unwrap()
                .promotion_abilities()
                .unwrap()
                .driver_protected(elite_xp)
        );

        let saved =
            crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let restored = crate::util::save_codec::deserialize(&saved).unwrap();
        let restored = owner.project_saved_scenario_rules(&restored).unwrap();
        assert_eq!(
            Some(tank),
            restored.object("TANK").unwrap().promotion_abilities()
        );
        // Continue both histories with identical current INI text. The retained
        // registry, not a private source-hash override, must distinguish them.
        let continued = |source: &str| {
            use crate::rules::native_processing::RulesLayerStack;
            let (_, trace) = RulesLayerStack::new(IniFile::from_str(source))
                .process()
                .unwrap()
                .into_ini_and_native_type_construction_trace();
            let processed = RulesLayerStack::new(IniFile::empty())
                .process_with_fixed_art_and_registry_state(
                    &IniFile::empty(),
                    trace.into_registry_state_discarding_events(),
                )
                .unwrap();
            crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap()
        };
        let retained = continued(root);
        let changed = continued(&root.replace("protected_driver", "radimmune"));
        assert_eq!(changed.source_ini_hash(), retained.source_ini_hash());
        assert_ne!(
            retained.simulation_config_hash(),
            changed.simulation_config_hash()
        );
    }
}
