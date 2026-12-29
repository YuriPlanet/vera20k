//! The rules a match played from a CnCNet recording follows in place of
//! VERA's own: the original's behaviour, the client's Phobos build and the
//! rule changes of the client release that made the recording.
//!
//! The value belongs to the match, as [`MatchCheatProfile`] does. A trusted
//! launch puts it in [`PersonalRules`], the scenario Rules owner writes it to
//! a reserved section once every authored layer has been read, and saves carry
//! it from there. The simulation never asks for it: it asks the behaviours
//! named in `ruleset/recording.rs`.
//!
//! [`MatchCheatProfile`]: crate::rules::personal_rules::MatchCheatProfile
//! [`PersonalRules`]: crate::rules::personal_rules::PersonalRules

use crate::rules::cncnet_client::CncnetClient;
use crate::rules::error::RulesError;
use crate::rules::ini_parser::IniFile;

/// Written only by the scenario Rules owner; authored Rules may not hold it.
const SECTION: &str = "VERA20K.Recording.v1";

/// VERA's own choices that have a rule key, set as the original plays.
/// `AStarCorridor=` is not here: it is the match's pathfinding choice.
pub(crate) const ORIGINAL_CHOICES: &str = "UnselectableSpawnedAircraft=no\n\
     StopSoldGattlingSound=no\n\
     PauseUncapturedTechAnims=no\n\
     CollapseDetachedBridges=no\n\
     CollapseIsolatedFences=no\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingRules {
    client: CncnetClient,
}

impl RecordingRules {
    pub const fn new(client: CncnetClient) -> Self {
        Self { client }
    }

    pub const fn client(self) -> CncnetClient {
        self.client
    }

    /// Adds the reserved section to fully read Rules. An authored one is
    /// refused in every match, so a map cannot ask for recorded rules.
    pub(crate) fn install(rules: Option<Self>, ini: &mut IniFile) -> Result<(), RulesError> {
        if sections(ini) != 0 {
            return Err(RulesError::ExtModule(
                "reserved recording section in fresh authored Rules".into(),
            ));
        }
        if let Some(rules) = rules {
            let section = format!("[{SECTION}]\nClient={}\n", rules.client.version());
            ini.merge_source_sections(&IniFile::from_str(&section), true);
        }
        Ok(())
    }

    /// The reserved section of a save's processed Rules.
    pub(crate) fn saved(ini: &IniFile) -> Result<Option<Self>, RulesError> {
        let count = sections(ini);
        if count == 0 {
            return Ok(None);
        }
        ini.section(SECTION)
            .filter(|section| count == 1 && section.entry_count() == 1)
            .and_then(|section| CncnetClient::from_version(&section.read_string("Client", "", 32)))
            .map(|client| Some(Self::new(client)))
            .ok_or(RulesError::InvalidSavedState("invalid recording rules"))
    }
}

fn sections(ini: &IniFile) -> usize {
    ini.section_names()
        .iter()
        .filter(|name| name.eq_ignore_ascii_case(SECTION))
        .count()
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "recording_rules_tests.rs"]
mod tests;
