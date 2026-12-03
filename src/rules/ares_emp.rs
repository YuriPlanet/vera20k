//! Retained ordinary Ares EMP configuration. Installed Ares3.0 Bullet46920B
//! and Techno6FAF0D consumers; Type suffix716132 and WH suffix75DEA0 own
//! the actual reads. This module owns no gameplay timer or offline latch.
use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct EmpTypeRules {
    modifier: NativeF64Bits,
    threshold: i32,
    immune: Option<bool>,
    sparkles: Option<Option<String>>,
    // These inactive bytes retain the released games' save layout; Ares keeps
    // rank flags only in PromotionAbilities.
    veteran_immune: bool,
    elite_immune: bool,
}
impl Default for EmpTypeRules {
    fn default() -> Self {
        Self {
            modifier: NativeF64Bits::ONE,
            threshold: -1,
            immune: None,
            sparkles: None,
            veteran_immune: false,
            elite_immune: false,
        }
    }
}
impl EmpTypeRules {
    pub(crate) fn modifier(&self) -> NativeF64Bits {
        self.modifier
    }
    pub(crate) fn threshold(&self) -> i32 {
        self.threshold
    }
    pub(crate) fn immune(&self) -> Option<bool> {
        self.immune
    }
    pub(crate) fn sparkles(&self) -> Option<Option<&str>> {
        self.sparkles.as_ref().map(|name| name.as_deref())
    }
    pub(crate) fn read_pass(&mut self, section: &IniSection, sparkle: Option<Option<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.immune = section.read_ares_nullable_bool("ImmuneToEMP", self.immune);
        self.modifier = section.read_ares_double_bits("EMP.Modifier", self.modifier);
        if let Some(sparkle) = sparkle {
            self.sparkles = Some(sparkle);
        }
        self.threshold = section.read_ares_emp_threshold("EMP.Threshold", self.threshold);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    fn corpus() -> serde_json::Value {
        serde_json::from_str(crate::test_fixture::text(
            "tools/rules_oracle/ares_emp.json",
        ))
        .unwrap()
    }
    #[test]
    fn ares_emp_native_bool_and_ability_readers() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for row in corpus()["flag_readers"].as_array().unwrap() {
            let kind = row["kind"].as_str().unwrap();
            let key = match kind {
                "enemies" => "AffectsEnemies",
                "owner" => "AffectsOwner",
                "abilities" => "VeteranAbilities",
                _ => panic!("unknown kind"),
            };
            let text = row["fixture"]["raw"]
                .as_str()
                .map_or(String::new(), |raw| format!("{key}={raw}\n"));
            let ini = IniFile::from_str(&format!("[T]\n{text}"));
            // Native missing/empty ReadString fixtures may have no retained
            // physical section body; exercise the reader with its empty view.
            let section = ini.section_or_empty("T");
            let expected = &row["result"]["bytes"];
            if kind == "abilities" {
                let mut config = crate::rules::ares_abilities::PromotionAbilities::default();
                let prior = IniFile::from_str("[T]\nVeteranAbilities=EMPIMMUNE\n");
                config.read_pass(prior.section_or_empty("T"));
                config.read_pass(section);
                assert_eq!(
                    config.emp_immune(100),
                    expected[0].as_i64().unwrap() != 0,
                    "{row}"
                );
            } else {
                let mut config = crate::rules::ares_warhead::AresWarheadRules::default();
                config.read_pass(section, None, None);
                if kind == "enemies" {
                    assert_eq!(
                        config.affects_enemies(),
                        expected[0].as_i64().unwrap() != 0,
                        "{row}"
                    );
                } else {
                    let expected = (expected[1].as_i64().unwrap() != 0)
                        .then(|| expected[0].as_i64().unwrap() != 0);
                    assert_eq!(config.affects_owner(), expected, "{row}");
                }
            }
        }
    }
}
