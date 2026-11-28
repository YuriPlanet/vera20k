use std::collections::BTreeMap;
use std::path::Path;

use super::{ClientIni, path_parts, relative_file_name, resolve_file, theme_file};

/// One non-header [Battles] row in the launcher's menu order. Each menu may
/// reuse section names from another menu; the index identifies a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientCampaign {
    pub id: String,
    pub chapter: String,
    pub group: String,
    pub description: String,
    pub scenario: String,
    /// The scenario must come from its loose file inside the selected package.
    pub loose_scenario: bool,
    pub cd: i32,
    pub final_movie: String,
    pub enabled: bool,
    pub no_difficulty: bool,
    pub build_off_ally: bool,
}

// In addition to the per-INI limits, bound work across a selector that
// points to many catalogs (including many references to the same file).
const MAX_CATALOGS: usize = 32;
const MAX_BATTLE_ROWS: usize = 4096;

pub(super) fn read(
    root: &Path,
    definitions: &ClientIni,
    theme_dir: Option<&str>,
) -> Result<Option<Vec<ClientCampaign>>, String> {
    let mut catalog = CampaignReader {
        root,
        rows: Vec::new(),
        visited_rows: 0,
    };
    // CampaignStory.ini documents the chapter-button and group formats in
    // the selector itself. Only the active resource names a menu; adjacent
    // backups and unlisted Battle*.ini files do not add missions.
    if let Some(path) = theme_file(root, theme_dir, "CampaignStory.ini")? {
        let selector = ClientIni::read(&path)?;
        let chapters = selector.entries("ChapterButtons");
        if chapters.len() > MAX_CATALOGS {
            return Err("Too many campaign chapters in ChapterButtons".into());
        }
        let mut groups = BTreeMap::new();
        for (_, value) in selector.entries("CampaignGroups") {
            let mut fields = value.split(',').map(str::trim);
            if let (Some(key), Some(display)) = (fields.next(), fields.next())
                && !display.is_empty()
            {
                groups.insert(key.to_ascii_lowercase(), display);
            }
        }
        for (index, (_, value)) in chapters.iter().enumerate() {
            let mut fields = value.split(',').map(str::trim);
            let (Some(title), Some(name)) = (fields.next(), fields.next()) else {
                continue;
            };
            let fallback = format!("Chapter {}", index + 1);
            catalog.append(
                name,
                if title.is_empty() { &fallback } else { title },
                &groups,
            )?;
        }
        if selector.section("ChapterButtons").is_some() {
            return Ok(Some(catalog.rows));
        }
    }

    // CampaignSelector.ReadMissionList tries INI/Battle.ini first (unless
    // IgnoreBattleIni); BattleFSFileName defaults to BattleFS.ini in INI/.
    // Numbered BattleFSFileName entries go with btnNewCampaign2, etc.
    // https://github.com/CnCNet/xna-cncnet-client/blob/6bc55d45/DXMainClient/DXGUI/Campaign/CampaignSelector.cs
    let menu =
        theme_file(root, theme_dir, "MainMenu.ini")?.and_then(|path| ClientIni::read(&path).ok());
    let label = |section: &str| {
        menu.as_ref()?
            .value(section, "Text")
            .filter(|s| !s.is_empty())
    };
    let title = label("btnNewCampaign").unwrap_or("Campaign");
    let groups = BTreeMap::new();
    let mut authored = !definitions.enabled("Settings", "IgnoreBattleIni")
        && catalog.append("INI/Battle.ini", title, &groups)?;
    let mut buttons = BTreeMap::new();
    let primary = definitions.value("Settings", "BattleFSFileName");
    if catalog.rows.is_empty() {
        let name = primary.unwrap_or("BattleFS.ini");
        if !name.is_empty() {
            authored |= primary.is_some();
            buttons.insert(1, name);
        }
    }
    for (key, name) in definitions.entries("Settings") {
        let lower = key.to_ascii_lowercase();
        if let Some(index) = lower
            .strip_prefix("battlefsfilename")
            .and_then(|s| s.parse::<u32>().ok())
            && index > 1
            && !name.is_empty()
        {
            authored = true;
            buttons.insert(index, name);
            if buttons.len() > MAX_CATALOGS {
                return Err("Too many numbered campaign buttons".into());
            }
        }
    }
    for (index, name) in buttons {
        // A path from this setting is relative to INI/, not the game root.
        if let Err(error) = path_parts(name) {
            log::warn!("Skipping campaign button {index}: {error}");
            continue;
        }
        let fallback = format!("Campaign {index}");
        let chapter = if index == 1 {
            title
        } else {
            label(&format!("btnNewCampaign{index}")).unwrap_or(&fallback)
        };
        authored |= catalog.append(&format!("INI/{name}"), chapter, &groups)?;
    }
    Ok(authored.then_some(catalog.rows))
}

struct CampaignReader<'a> {
    root: &'a Path,
    rows: Vec<ClientCampaign>,
    visited_rows: usize,
}

impl CampaignReader<'_> {
    fn append(
        &mut self,
        name: &str,
        chapter: &str,
        groups: &BTreeMap<String, &str>,
    ) -> Result<bool, String> {
        let source = resolve_file(self.root, name)
            .and_then(|path| path.map(|path| ClientIni::read(&path)).transpose());
        let ini = match source {
            Ok(Some(ini)) => ini,
            Ok(None) => return Ok(false),
            Err(error) => {
                log::warn!("Skipping the campaign chapter {name:?}: {error}");
                return Ok(true);
            }
        };
        let battles = ini.entries("Battles");
        self.visited_rows += battles.len();
        if self.visited_rows > MAX_BATTLE_ROWS {
            return Err("Too many [Battles] rows across the campaign menus".into());
        }
        let mut header = "";
        for (_, id) in battles {
            if ini.entries(id).is_empty() {
                continue;
            }
            // CnCNet Mission.cs and CampaignSelector.LoadMissionsWithFilter:
            // an empty scenario is a group header; Enabled=no disables launch.
            let description = ini.value(id, "Description").unwrap_or(id);
            let scenario = ini.value(id, "Scenario").unwrap_or_default();
            if scenario.is_empty() {
                header = description;
                continue;
            }
            let (scenario, loose_scenario, available) = match resolve_file(self.root, scenario) {
                Ok(Some(path)) => (relative_file_name(self.root, &path)?, true, true),
                Ok(None) if !scenario.contains(['/', '\\']) => (scenario.to_owned(), false, true), // MIX
                Ok(None) => (scenario.replace('\\', "/"), true, false),
                Err(_) => continue,
            };
            let group = ini
                .value(id, "Group")
                .filter(|s| !s.is_empty())
                .unwrap_or(header);
            let enabled = ini.value(id, "Enabled").is_none() || ini.enabled(id, "Enabled");
            self.rows.push(ClientCampaign {
                id: id.clone(),
                chapter: chapter.to_owned(),
                group: groups
                    .get(&group.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(group)
                    .to_owned(),
                description: description.to_owned(),
                cd: ini
                    .value(id, "CD")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                final_movie: ini.value(id, "FinalMovie").unwrap_or("none").to_owned(),
                enabled: enabled && available,
                no_difficulty: ini.enabled(id, "NoDifficulty"),
                build_off_ally: ini.enabled(id, "BuildOffAlly"),
                scenario,
                loose_scenario,
            });
        }
        Ok(true)
    }
}
