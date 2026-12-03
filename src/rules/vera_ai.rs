//! VERA AI: computer players that read VERA's own values for some of
//! gamemd's AI keys (docs/en/vera-ai.md).
//!
//! VERA improvement. Each computer house carries the AI it plays
//! ([`AiProfile`]), chosen once by the skirmish launch. A house that plays
//! Original AI reads the match's rules exactly as gamemd does: every consumer
//! keeps its native read and only takes the list it indexes from
//! [`AiRules`].

use std::borrow::Cow;

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::parse_read_double;
use crate::rules::ruleset::RuleSet;

/// Which AI plays a house.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum AiProfile {
    /// gamemd's AI on the match's rules: every human, campaign and map
    /// house, and a computer whose match turns VERA AI off. The first
    /// variant, so a save from before VERA AI converts its houses to the AI
    /// they played.
    #[default]
    Original,
    /// VERA AI: gamemd's AI with VERA AI's own value for each key
    /// [`VeraAiRules`] sets.
    Vera,
}

/// VERA AI's values, read from the built-in `vera_ai.ini`. Every list runs
/// hardest first, as the rules' own difficulty lists do; `None` keeps the
/// match's value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VeraAiRules {
    team_delays: Option<Vec<i32>>,
    total_ai_team_cap: Option<Vec<i32>>,
    minimum_ai_defensive_teams: Option<Vec<i32>>,
    maximum_ai_defensive_teams: Option<Vec<i32>>,
    /// The Allied, Soviet and third side's base-defense counts.
    base_defense_counts: [Option<Vec<i32>>; 3],
    repair_delay: Option<Vec<f64>>,
    ai_super_defense_probability: Option<Vec<i32>>,
    disabled_disguise_detection_percent: Option<Vec<i32>>,
    ai_auto_deploy_frame_delay: Option<Vec<i32>>,
    /// The money it holds before it plans another war factory.
    extra_factory_credits: Option<Vec<i32>>,
    /// The most war factories it plans, the first included.
    war_factory_counts: Option<Vec<i32>>,
}

impl VeraAiRules {
    /// The values built into the game.
    pub fn built_in() -> Self {
        IniFile::from_str(include_str!("vera_ai.ini"))
            .section("VeraAI")
            .map_or_else(Self::default, Self::read)
    }

    /// `[VeraAI]`. Each list reads as the match's own key does
    /// (`DifficultyClass::ReadINI_IntVector @ 0x00475D70`); `RepairDelay=`
    /// reads each comma-separated token as ReadDouble reads one value.
    fn read(section: &IniSection) -> Self {
        let list = |key: &str| section.read_int_list(key);
        Self {
            team_delays: list("TeamDelays"),
            total_ai_team_cap: list("TotalAITeamCap"),
            minimum_ai_defensive_teams: list("MinimumAIDefensiveTeams"),
            maximum_ai_defensive_teams: list("MaximumAIDefensiveTeams"),
            base_defense_counts: [
                list("AlliedBaseDefenseCounts"),
                list("SovietBaseDefenseCounts"),
                list("ThirdBaseDefenseCounts"),
            ],
            repair_delay: section
                .read_list("RepairDelay", 0x200)
                .map(|tokens| tokens.into_iter().map(parse_read_double).collect()),
            ai_super_defense_probability: list("AISuperDefenseProbability"),
            disabled_disguise_detection_percent: list("DisabledDisguiseDetectionPercent"),
            ai_auto_deploy_frame_delay: list("AIAutoDeployFrameDelay"),
            extra_factory_credits: list("ExtraFactoryCredits"),
            war_factory_counts: list("WarFactoryCounts"),
        }
    }
}

/// The scenario root a selected mod supplies: its computers play Original AI
/// (`[General] VeraAI=no`) unless the root sets `VeraAI=`. VERA AI's values
/// are tuned for the original game's rules, and a mod's own rules set its own
/// AI keys; a mod that wants VERA AI writes `VeraAI=yes`. A mod that ships no
/// rules plays the original game's, and VERA AI with them. The Original AI
/// switch, composed before this, already sets the key.
pub(crate) fn mod_scenario_root(root: Cow<'_, IniFile>) -> Cow<'_, IniFile> {
    if root
        .section("General")
        .is_some_and(|general| general.is_present("VeraAI"))
    {
        return root;
    }
    let mut root = root.into_owned();
    root.merge_source_sections(&IniFile::from_str("[General]\nVeraAI=no\n"), true);
    Cow::Owned(root)
}

/// The AI values one house reads: VERA AI's where the house plays VERA AI
/// and VERA AI sets the key, else the match's rules.
#[derive(Clone, Copy)]
pub struct AiRules<'a> {
    rules: &'a RuleSet,
    vera: Option<&'a VeraAiRules>,
}

impl<'a> AiRules<'a> {
    pub(crate) fn new(rules: &'a RuleSet, profile: AiProfile) -> Self {
        let vera = (profile == AiProfile::Vera).then(|| rules.vera_ai());
        Self { rules, vera }
    }

    fn list(&self, vera: fn(&VeraAiRules) -> &Option<Vec<i32>>, own: &'a [i32]) -> &'a [i32] {
        self.vera
            .and_then(|vera_rules| vera(vera_rules).as_deref())
            .unwrap_or(own)
    }

    /// `[General] TeamDelays=`: frames between team-creation checks.
    pub fn team_delays(&self) -> &'a [i32] {
        self.list(|v| &v.team_delays, &self.rules.general.team_delays)
    }

    /// `[General] TotalAITeamCap=`.
    pub fn total_ai_team_cap(&self) -> &'a [i32] {
        self.list(
            |v| &v.total_ai_team_cap,
            &self.rules.general.total_ai_team_cap,
        )
    }

    /// `[General] MinimumAIDefensiveTeams=`.
    pub fn minimum_ai_defensive_teams(&self) -> &'a [i32] {
        self.list(
            |v| &v.minimum_ai_defensive_teams,
            &self.rules.general.minimum_ai_defensive_teams,
        )
    }

    /// `[General] MaximumAIDefensiveTeams=`.
    pub fn maximum_ai_defensive_teams(&self) -> &'a [i32] {
        self.list(
            |v| &v.maximum_ai_defensive_teams,
            &self.rules.general.maximum_ai_defensive_teams,
        )
    }

    /// `[General] AISuperDefenseProbability=`. Original RA2's game.exe
    /// reads no such key, so in RA2 Mode VERA AI keeps the match's.
    pub fn ai_super_defense_probability(&self) -> &'a [i32] {
        let own = &self.rules.general.ai_super_defense_probability;
        if self.rules.ra2() {
            return own;
        }
        self.list(|v| &v.ai_super_defense_probability, own)
    }

    /// `[General] DisabledDisguiseDetectionPercent=`.
    pub fn disabled_disguise_detection_percent(&self) -> &'a [i32] {
        self.list(
            |v| &v.disabled_disguise_detection_percent,
            &self.rules.general.disabled_disguise_detection_percent,
        )
    }

    /// `[General] AIAutoDeployFrameDelay=`.
    pub fn ai_auto_deploy_frame_delay(&self) -> &'a [i32] {
        self.list(
            |v| &v.ai_auto_deploy_frame_delay,
            &self.rules.general.ai_auto_deploy_frame_delay,
        )
    }

    /// VERA AI's base-defense counts for side 0 to 2; `None` where the house
    /// reads the match's (its side's Ares `AI.BaseDefenseCounts=` or the
    /// side-index list).
    pub fn vera_base_defense_counts(&self, side: i32) -> Option<&'a [i32]> {
        let index = usize::try_from(side).ok()?;
        self.vera?.base_defense_counts.get(index)?.as_deref()
    }

    /// VERA AI's `RepairDelay=` list; `None` where the house keeps its
    /// difficulty row's.
    pub fn vera_repair_delay(&self) -> Option<&'a [f64]> {
        self.vera?.repair_delay.as_deref()
    }

    /// VERA AI's `ExtraFactoryCredits=`: the money it holds before it plans
    /// another war factory; `None` for Original AI, which plans one.
    pub fn vera_extra_factory_credits(&self) -> Option<&'a [i32]> {
        self.vera?.extra_factory_credits.as_deref()
    }

    /// VERA AI's `WarFactoryCounts=`: the most war factories it plans, the
    /// first included.
    pub fn vera_war_factory_counts(&self) -> Option<&'a [i32]> {
        self.vera?.war_factory_counts.as_deref()
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    /// Each key the built-in file sets reads as a list for the three
    /// difficulties.
    #[test]
    fn built_in_file_sets_its_keys_for_three_difficulties() {
        let rules = VeraAiRules::built_in();
        let lists = [
            &rules.team_delays,
            &rules.total_ai_team_cap,
            &rules.base_defense_counts[0],
            &rules.base_defense_counts[1],
            &rules.base_defense_counts[2],
            &rules.ai_super_defense_probability,
            &rules.disabled_disguise_detection_percent,
            &rules.ai_auto_deploy_frame_delay,
            &rules.extra_factory_credits,
            &rules.war_factory_counts,
        ];
        for list in lists {
            assert_eq!(list.as_ref().map(Vec::len), Some(3), "{list:?}");
        }
        assert_eq!(rules.repair_delay.as_ref().map(Vec::len), Some(3));
    }

    /// game.exe reads no `AISuperDefenseProbability=`: in RA2 Mode VERA AI
    /// keeps the match's list.
    #[test]
    fn ra2_vera_ai_keeps_the_matchs_super_defense_probability() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nAISuperDefenseProbability=1,2,3\n",
        ))
        .unwrap();
        let vera = |rules: &RuleSet| {
            AiRules::new(rules, AiProfile::Vera)
                .ai_super_defense_probability()
                .to_vec()
        };
        assert_ne!(vera(&rules), vec![1, 2, 3]);
        rules.set_ra2_for_test(true);
        assert_eq!(vera(&rules), vec![1, 2, 3]);
    }
}
