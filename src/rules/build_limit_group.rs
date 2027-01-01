//! Phobos per-TechnoType Build Limit Group rules.
//!
//! Source: `Ext/TechnoType/Body.h` constructor defaults and
//! `Ext/TechnoType/Body.cpp` `LoadFromINIFile` (`BuildLimitGroup.*` keys),
//! with the two `[General]` defaults in [`super::phobos_globals::PhobosGlobals`].
//! The Phobos reader records the keys through `phobos_read`, so any of them
//! selects Phobos for the game; stock data leaves the group empty.

use crate::rules::ini_parser::IniSection;
use crate::rules::phobos_switch::phobos_read;

/// One TechnoType's `BuildLimitGroup.*` block. Empty/absent `Types` or `Nums`
/// keeps the group inactive, as `HouseExt::ReachedBuildLimit` answers false
/// when either list is empty.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BuildLimitGroupRules {
    /// `BuildLimitGroup.Types=`: TechnoType IDs sharing this group's limit.
    /// Stored upper-case; lookup is case-insensitive.
    pub types: Vec<String>,
    /// `BuildLimitGroup.Nums=`: one total limit or per-type limits paired by
    /// index with `types`. Negative entries are clamped to zero.
    pub nums: Vec<i32>,
    /// `BuildLimitGroup.Factor=`: capacity occupied by one owned instance of
    /// this type; constructor default 1, clamped to at least 1.
    pub factor: i32,
    /// `BuildLimitGroup.ContentIfAnyMatch=`: unset inherits
    /// `[General] BuildLimitGroup.ContentIfAnyMatch`.
    pub content_if_any_match: Option<bool>,
    /// `BuildLimitGroup.NotBuildableIfQueueMatch=`: unset inherits
    /// `[General] BuildLimitGroup.NotBuildableIfQueueMatch`.
    pub not_buildable_if_queue_match: Option<bool>,
    /// `BuildLimitGroup.ExtraLimit.Types=`: owned types that raise the limit.
    pub extra_limit_types: Vec<String>,
    /// `BuildLimitGroup.ExtraLimit.Nums=`: capacity each matching extra
    /// instance adds to every limit, paired by index with `extra_limit_types`.
    pub extra_limit_nums: Vec<i32>,
    /// `BuildLimitGroup.ExtraLimit.MaxCount=`: per-extra-type count cap;
    /// zero or negative means uncapped.
    pub extra_limit_max_count: Vec<i32>,
    /// `BuildLimitGroup.ExtraLimit.MaxNum=`: upper bound applied to each limit
    /// after every extra type adds capacity; zero or negative means uncapped.
    pub extra_limit_max_num: i32,
    /// Whether any `BuildLimitGroup.*` key was present in the section, so a
    /// type that authored only a partial block still enters the rules digest.
    pub authored: bool,
}

impl Default for BuildLimitGroupRules {
    fn default() -> Self {
        Self {
            types: Vec::new(),
            nums: Vec::new(),
            factor: 1,
            content_if_any_match: None,
            not_buildable_if_queue_match: None,
            extra_limit_types: Vec::new(),
            extra_limit_nums: Vec::new(),
            extra_limit_max_count: Vec::new(),
            extra_limit_max_num: 0,
            authored: false,
        }
    }
}

impl BuildLimitGroupRules {
    /// Read the complete block from one TechnoType section. Runs inside
    /// `phobos_read` so every key read is recorded as a Phobos input.
    pub fn read(section: &IniSection) -> Self {
        phobos_read(|| Self::read_inner(section))
    }

    fn read_inner(section: &IniSection) -> Self {
        let types = read_type_list(section, "BuildLimitGroup.Types");
        let nums = section
            .read_phobos_int_list("BuildLimitGroup.Nums")
            .unwrap_or_default()
            .into_iter()
            .map(|limit| limit.max(0))
            .collect();
        let factor = section.read_phobos_int("BuildLimitGroup.Factor", 1).max(1);
        let content_if_any_match =
            section.read_phobos_nullable_bool("BuildLimitGroup.ContentIfAnyMatch", None);
        let not_buildable_if_queue_match =
            section.read_phobos_nullable_bool("BuildLimitGroup.NotBuildableIfQueueMatch", None);
        let extra_limit_types = read_type_list(section, "BuildLimitGroup.ExtraLimit.Types");
        let extra_limit_nums = section
            .read_phobos_int_list("BuildLimitGroup.ExtraLimit.Nums")
            .unwrap_or_default();
        let extra_limit_max_count = section
            .read_phobos_int_list("BuildLimitGroup.ExtraLimit.MaxCount")
            .unwrap_or_default();
        let extra_limit_max_num = section
            .read_phobos_int("BuildLimitGroup.ExtraLimit.MaxNum", 0)
            .max(0);
        let authored = [
            "BuildLimitGroup.Types",
            "BuildLimitGroup.Nums",
            "BuildLimitGroup.Factor",
            "BuildLimitGroup.ContentIfAnyMatch",
            "BuildLimitGroup.NotBuildableIfQueueMatch",
            "BuildLimitGroup.ExtraLimit.Types",
            "BuildLimitGroup.ExtraLimit.Nums",
            "BuildLimitGroup.ExtraLimit.MaxCount",
            "BuildLimitGroup.ExtraLimit.MaxNum",
        ]
        .iter()
        .any(|key| section.is_present(key));
        Self {
            types,
            nums,
            factor,
            content_if_any_match,
            not_buildable_if_queue_match,
            extra_limit_types,
            extra_limit_nums,
            extra_limit_max_count,
            extra_limit_max_num,
            authored,
        }
    }

    /// A group limits anything only when both `Types` and `Nums` are nonempty.
    pub fn is_configured(&self) -> bool {
        !self.types.is_empty() && !self.nums.is_empty()
    }
}

/// Phobos `ValueableVector<TechnoTypeClass*>`: comma tokens, none markers
/// dropped, type names upper-cased for case-insensitive lookup and a stable
/// digest. Duplicates are kept as authored, as the native loop counts each
/// list entry.
fn read_type_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_list(key, 0x800)
        .map(|tokens| {
            tokens
                .into_iter()
                .map(str::trim)
                .filter(|token| {
                    !token.is_empty() && !crate::rules::ini_parser::is_native_none_type_name(token)
                })
                .map(str::to_ascii_uppercase)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn rules_with(extra: &str) -> RuleSet {
        let ini = format!(
            "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
             [InfantryTypes]\n0=A\n1=B\n2=C\n\
             [BuildingTypes]\n0=FACTORY\n1=UPGRADE\n\
             [General]\n{extra}\
             [A]\nStrength=100\nBuildLimitGroup.Types=A,B,C\nBuildLimitGroup.Nums=3\n\
             BuildLimitGroup.Factor=2\nBuildLimitGroup.ContentIfAnyMatch=yes\n\
             BuildLimitGroup.NotBuildableIfQueueMatch=yes\n\
             BuildLimitGroup.ExtraLimit.Types=FACTORY,UPGRADE\n\
             BuildLimitGroup.ExtraLimit.Nums=2,4\n\
             BuildLimitGroup.ExtraLimit.MaxCount=3,5\n\
             BuildLimitGroup.ExtraLimit.MaxNum=9\n\
             [B]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,2\n\
             [C]\nStrength=100\nBuildLimitGroup.Types=,none,A\nBuildLimitGroup.Nums=-4,3,2\n\
             [FACTORY]\nStrength=100\n[UPGRADE]\nStrength=100\n"
        );
        RuleSet::from_ini(&IniFile::from_str(&ini)).expect("valid rules")
    }

    #[test]
    fn techno_group_keys_parse_and_select_phobos() {
        let rules = rules_with("");
        assert!(rules.phobos());
        let a = rules.object("A").expect("A exists");
        let group = &a.build_limit_group;
        assert_eq!(group.types, ["A", "B", "C"]);
        assert_eq!(group.nums, [3]);
        assert_eq!(group.factor, 2);
        assert_eq!(group.content_if_any_match, Some(true));
        assert_eq!(group.not_buildable_if_queue_match, Some(true));
        assert_eq!(group.extra_limit_types, ["FACTORY", "UPGRADE"]);
        assert_eq!(group.extra_limit_nums, [2, 4]);
        assert_eq!(group.extra_limit_max_count, [3, 5]);
        assert_eq!(group.extra_limit_max_num, 9);
        assert!(group.is_configured());

        let c = rules.object("C").expect("C exists");
        assert_eq!(c.build_limit_group.types, ["A"]);
        assert_eq!(c.build_limit_group.nums, [0, 3, 2]);
        assert_eq!(c.build_limit_group.factor, 1);
        assert_eq!(c.build_limit_group.content_if_any_match, None);
        assert_eq!(c.build_limit_group.extra_limit_max_num, 0);
        assert_eq!(c.build_limit_group.authored, true);
    }

    #[test]
    fn global_defaults_parse_independently_and_stay_off_phobos_when_absent() {
        let rules = rules_with(
            "BuildLimitGroup.ContentIfAnyMatch=yes\nBuildLimitGroup.NotBuildableIfQueueMatch=yes\n",
        );
        assert!(rules.phobos());
        assert!(rules.phobos_globals.build_limit_group_content_if_any_match);
        assert!(
            rules
                .phobos_globals
                .build_limit_group_not_buildable_if_queue_match
        );

        let global_only = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
             [InfantryTypes]\n0=A\n[General]\n\
             BuildLimitGroup.ContentIfAnyMatch=yes\n\
             [A]\nStrength=100\n",
        ))
        .expect("global-only rules");
        assert!(global_only.phobos());
        assert!(
            global_only
                .phobos_globals
                .build_limit_group_content_if_any_match
        );
        assert!(
            !global_only
                .phobos_globals
                .build_limit_group_not_buildable_if_queue_match
        );
        assert!(!global_only.object("A").unwrap().build_limit_group.authored);

        let stock = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=C0\n[C0]\nSide=GDI\n[InfantryTypes]\n0=A\n[A]\nStrength=100\n",
        ))
        .expect("stock rules");
        assert!(!stock.phobos());
        assert!(!stock.object("A").unwrap().build_limit_group.authored);
        assert!(!stock.phobos_globals.build_limit_group_content_if_any_match);
        assert!(
            !stock
                .phobos_globals
                .build_limit_group_not_buildable_if_queue_match
        );
    }
}
