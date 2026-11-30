//! Process-retained BATTLEMD campaign definitions.
//!
//! `CampaignClass::ReadList @ 0x0046CE10` appends or reuses definitions;
//! `CampaignClass::ReadINI @ 0x0046CCD0` reads their current fields. The
//! original list survives ClearScene, which rereads the campaign sources.
//! The native corpus is `tools/input_oracle/campaign_start.json`.
//! `DebugOnly=` (`0x0046CD5E`) and `Description=` (`0x0046CD7B`, or
//! `0x0046CDA3` when DebugOnly) are not read: nothing displays a campaign
//! description yet. Ares's CampaignExt adds `HoverSound=`, which only its
//! campaign menu plays; its `DebugOnly=` and `Summary=` belong to the list
//! mode VERA does not show (residual R1, docs/ares-sidebar-ui-hooks.md).

use crate::rules::ini_parser::{IniFile, IniSection, is_native_none_type_name};
use crate::rules::movies::MovieRegistry;
use crate::rules::native_processing::abstract_type_stored_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignDefinition {
    id: String,
    cd: i32,
    scenario: String,
    final_movie: i32,
    enabled: bool,
    /// Ares `CampaignExt::HoverSound` (`AresFixedString<0x20>`): `None` until
    /// a read finds the campaign's section, where the extension initializes.
    hover_sound: Option<String>,
}

impl CampaignDefinition {
    fn new(incoming_id: &str) -> Self {
        // Campaign ctor46CB60: CD/final movie -1, empty Scenario.
        Self {
            id: abstract_type_stored_id(incoming_id),
            cd: -1,
            scenario: String::new(),
            final_movie: -1,
            enabled: true,
            hover_sound: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cd(&self) -> i32 {
        self.cd
    }

    pub fn scenario(&self) -> &str {
        &self.scenario
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn final_movie(&self) -> i32 {
        self.final_movie
    }

    /// Ares's hover sound for the campaign menu; empty for none.
    pub fn hover_sound(&self) -> &str {
        self.hover_sound.as_deref().unwrap_or_default()
    }

    /// Ares CampaignExt (hook 0x46CD56, Ares.dll 1001B050, past ReadINI's
    /// section check): its first load initializes the sound by ID
    /// (`Initialize`, `strcmpi`), then `HoverSound=` replaces it and `none`
    /// or `<none>` clears it (`AresFixedString<0x20>::Read`). Every game
    /// reads it; only the Ares campaign menu plays it.
    fn read_ares_hover_sound(&mut self, section: &IniSection) {
        let id = &self.id;
        let sound = self.hover_sound.get_or_insert_with(|| {
            [
                ("ALL1", "AlliedCampaignSelect"),
                ("SOV1", "SovietCampaignSelect"),
                ("TUT1", "BootCampSelect"),
            ]
            .into_iter()
            .find(|(campaign, _)| id.eq_ignore_ascii_case(campaign))
            .map_or_else(String::new, |(_, sound)| sound.to_owned())
        });
        if let Some(value) = section.read_name("HoverSound", 0x20) {
            *sound = if is_native_none_type_name(value) {
                String::new()
            } else {
                value.to_owned()
            };
        }
    }
}

#[derive(Debug, Default)]
pub struct CampaignRegistry {
    entries: Vec<CampaignDefinition>,
    client_catalog: bool,
}

impl CampaignRegistry {
    /// Client selectors assign an index to each authored mission in list order.
    /// IDs may repeat across chapters; the menu launches the selected index.
    pub fn from_client(
        missions: &[crate::assets::client_install::ClientCampaign],
        movies: &MovieRegistry,
    ) -> Self {
        Self {
            entries: missions
                .iter()
                .map(|mission| CampaignDefinition {
                    id: mission.id.clone(),
                    cd: mission.cd,
                    scenario: mission.scenario.clone(),
                    final_movie: movies.find_index(&mission.final_movie),
                    enabled: mission.enabled,
                    hover_sound: None,
                })
                .collect(),
            client_catalog: true,
        }
    }

    pub fn is_client_catalog(&self) -> bool {
        self.client_catalog
    }

    /// Read the source-order list using each entry's original 32-byte buffer.
    /// Lookup compares the full incoming spelling against the stored ID;
    /// a repeated overlong spelling can therefore append equal stored IDs.
    pub fn apply_ini(&mut self, ini: &IniFile, movies: &MovieRegistry) {
        let Some(list) = ini.section("Battles") else {
            return;
        };
        for key in list.keys() {
            let incoming = list.read_string(key, "", 32);
            let index = self.find_index(&incoming).unwrap_or_else(|| {
                let index = self.entries.len();
                self.entries.push(CampaignDefinition::new(&incoming));
                index
            });
            let entry = &mut self.entries[index];
            // AbstractType::ReadINI410A60 admits only the stored exact-case
            // section. A missing body preserves the constructor/current state.
            let Some(section) = ini.section(&entry.id) else {
                continue;
            };
            entry.cd = section.read_int("CD", entry.cd);
            entry.final_movie = section.read_movie("FinalMovie", entry.final_movie, movies);
            entry.scenario = section.read_string("Scenario", &entry.scenario, 512);
            entry.scenario.make_ascii_uppercase();
            entry.read_ares_hover_sound(section);
        }
    }

    /// Original CampaignClass::FindIndex46CC90, first case-insensitive ID.
    pub fn find_index(&self, incoming: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.id.eq_ignore_ascii_case(incoming))
    }

    pub fn get(&self, index: usize) -> Option<&CampaignDefinition> {
        self.entries.get(index)
    }

    /// The definitions in `[Battles]` list order.
    pub fn iter(&self) -> impl Iterator<Item = &CampaignDefinition> {
        self.entries.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn ares_hover_sounds_start_from_the_id_and_follow_the_section() {
        // The loader drops an empty value, and with it a section left
        // empty: `[TUT1]` keeps `CD` so that it is there.
        let ini = IniFile::from_str(
            "[Battles]\n1=ALL1\n2=sov1\n3=YURI1\n4=TUT1\n5=NOBODY\n\
             [ALL1]\nScenario=ALL01SMD.MAP\n[sov1]\nHoverSound=none\n\
             [YURI1]\nHoverSound=YuriCampaignSelect\n[TUT1]\nCD=1\nHoverSound=\n",
        );
        let mut campaigns = CampaignRegistry::default();
        campaigns.apply_ini(&ini, &MovieRegistry::default());
        let sound = |id| {
            campaigns
                .get(campaigns.find_index(id).unwrap())
                .unwrap()
                .hover_sound()
        };
        assert_eq!(sound("ALL1"), "AlliedCampaignSelect");
        assert_eq!(sound("SOV1"), "", "none clears the ID's sound");
        assert_eq!(sound("YURI1"), "YuriCampaignSelect");
        assert_eq!(sound("TUT1"), "BootCampSelect", "an empty value keeps it");
        assert_eq!(sound("NOBODY"), "", "no section, no extension load");
    }
}
