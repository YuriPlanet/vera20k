//! Read portable external client catalogs without running their launcher.
//!
//! These UTF-8 client metadata files (`ClientDefinitions.ini`, `MPMaps.ini`,
//! `BattleFS.ini`, etc.) are not gamemd INIs; their plural GameModes and
//! relative paths are interpreted here, before the existing game readers
//! consume selected files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::util::{case_insensitive_path, file_system};

mod campaigns;
pub use campaigns::ClientCampaign;

const MAX_INI_BYTES: usize = 4 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 4096;
const MAX_ENTRIES: usize = 65_536;

/// Which top-level DLL names the client's Windows launcher asks Syringe to
/// consider, and the game executable named in that launch.
#[derive(Debug)]
pub enum ResourceDlls {
    None,
    All,
    Include(Vec<String>),
}

impl ResourceDlls {
    // With a separate launcher, the quoted game name comes before any extra
    // arguments. Syringe reads include flags only before that first quote.
    fn from_launch(ini: &ClientIni) -> Self {
        let game = ini.value("Settings", "GameExecutableNames");
        let wrapper = ini.value("Settings", "GameLauncherExecutableName");
        let extra = ini.value("Settings", "ExtraCommandLineParams");
        let game = game
            .unwrap_or("Game.exe")
            .split(',')
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let wrapper = wrapper.unwrap_or_default();
        let (target, flags) = if wrapper.eq_ignore_ascii_case("Syringe.exe") {
            (game, "")
        } else if wrapper.is_empty() && game.eq_ignore_ascii_case("Syringe.exe") {
            let mut arguments = extra.unwrap_or_default().splitn(3, '"');
            match (arguments.next(), arguments.next(), arguments.next()) {
                (Some(flags), Some(target), Some(_)) => (target.trim_matches(' '), flags),
                _ => return Self::None,
            }
        } else {
            return Self::None;
        };
        // The stock filename slots are established for this host.
        if !target.eq_ignore_ascii_case("gamemd.exe") {
            return Self::None;
        }
        let filters: Vec<_> = flags
            .split(' ')
            .filter_map(|flag| {
                let (_, pattern) = flag.split_once("-i=")?;
                Some(pattern.to_owned())
            })
            .collect();
        if filters.is_empty() {
            Self::All
        } else {
            Self::Include(filters)
        }
    }

    pub fn host_for(&self, dll_basename: &str) -> Option<&'static str> {
        let allowed = match self {
            Self::None => false,
            Self::All => true,
            Self::Include(patterns) => patterns
                .iter()
                .any(|pattern| matches_dll_name(pattern, dll_basename)),
        };
        allowed.then_some("gamemd.exe")
    }
}

/// Match the ordinary long-filename `*` and `?` patterns used by FindFirstFile.
/// Comparisons use only the long basename from the selected directory. At
/// a period or end of name, Win32 advances past any remaining question marks.
/// https://github.com/dotnet/runtime/blob/main/src/libraries/System.Private.CoreLib/src/System/IO/Enumeration/FileSystemName.cs
fn matches_dll_name(pattern: &str, name: &str) -> bool {
    let mut tokens = pattern.chars();
    let mut letters = name.chars();
    let mut star = None;
    while let Some(letter) = letters.clone().next() {
        match tokens.next() {
            Some('*') => star = Some((tokens.clone(), letters.clone())),
            Some('?') if letter == '.' => (),
            Some(token) if token == '?' || token.eq_ignore_ascii_case(&letter) => {
                letters.next();
            }
            _ => {
                let Some((after, skipped)) = star.as_mut() else {
                    return false;
                };
                if skipped.next().is_none() {
                    return false;
                }
                tokens = after.clone();
                letters = skipped.clone();
            }
        }
    }
    tokens.all(|token| matches!(token, '*' | '?'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientInstall {
    pub maps: Vec<ClientMap>,
    pub modes: Vec<ClientMode>,
    /// None leaves the game's BATTLEMD list in charge. An authored selector
    /// with no usable missions keeps its own empty list.
    pub campaigns: Option<Vec<ClientCampaign>>,
    pub theme: ClientTheme,
    /// Default-enabled Skirmish `GameOptions.ini` map-code files
    /// (`Checked=True` checkboxes with `CustomIniPath=`, plus
    /// `DataWriteMode=MapCode` dropdowns at `DefaultIndex`), in declaration order.
    pub default_option_code: Vec<PathBuf>,
    /// Map-code INI selected by a `GameOptions.ini` dropdown whose
    /// `OptionName` is `Superweapons` when VERA's Superweapons lobby option is
    /// off. Such clients use map code instead of the stock shell flag; the last
    /// item is the option that disables them.
    pub superweapon_disabled_code: Option<PathBuf>,
}

/// Optional launcher artwork for equivalent VERA screens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientTheme {
    pub startup_splash: Option<PathBuf>,
    pub skirmish_background: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientMap {
    /// Actual spelling relative to the selected folder, with `/` separators.
    pub file_name: String,
    pub display_name: Option<String>,
    pub game_modes: Vec<String>,
    pub min_players: Option<u8>,
    pub max_players: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientMode {
    pub name: String,
    pub map_code: Option<PathBuf>,
    pub teams: ClientTeamRules,
    /// Only populated for a mode that switches off default checkboxes.
    pub option_code: Option<Vec<PathBuf>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientTeamRules {
    pub force_no_teams: bool,
    pub disable_build_off_ally: bool,
    pub disable_ingame_allying: bool,
}

impl ClientInstall {
    /// None means there is no recognized launcher catalog in the folder.
    pub fn read(root: &Path) -> Result<Option<Self>, String> {
        Ok(Self::read_with_resource_dlls(root)?.0)
    }

    pub fn read_with_resource_dlls(root: &Path) -> Result<(Option<Self>, ResourceDlls), String> {
        let root = canonical(root)?;
        let Some(definitions) = resolve_file(&root, "Resources/ClientDefinitions.ini")? else {
            return Ok((None, ResourceDlls::All));
        };
        let definitions = ClientIni::read(&definitions)?;
        let resource_dlls = ResourceDlls::from_launch(&definitions);
        let theme_dir = selected_theme_dir(&root, &definitions);
        let options = game_options(&root, theme_dir);
        let (default_option_code, superweapon_disabled_code) =
            read_default_option_code(&root, &options, &[]);
        let mut client = Self {
            maps: Vec::new(),
            modes: Vec::new(),
            campaigns: campaigns::read(&root, &definitions, theme_dir).unwrap_or_else(|error| {
                log::warn!("Skipping the client's campaign catalog: {error}");
                Some(Vec::new())
            }),
            theme: read_theme(&root, theme_dir),
            default_option_code,
            superweapon_disabled_code,
        };
        match client.read_multiplayer(&root, &definitions, &options) {
            Ok(false) if client.campaigns.is_none() => return Ok((None, resource_dlls)),
            Err(error) => {
                log::warn!("Skipping the client's multiplayer catalog: {error}");
            }
            Ok(_) => (),
        }
        Ok((Some(client), resource_dlls))
    }

    fn read_multiplayer(
        &mut self,
        root: &Path,
        definitions: &ClientIni,
        options: &ClientIni,
    ) -> Result<bool, String> {
        let catalog_name = definitions
            .value("Settings", "MPMapsPath")
            .filter(|name| !name.is_empty());
        let Some(catalog) = resolve_file(root, catalog_name.unwrap_or("INI/MPMaps.ini"))? else {
            return match catalog_name {
                Some(name) => Err(format!("Client map catalog is unavailable: {name}")),
                None => Ok(false),
            };
        };
        let catalog = ClientIni::read(&catalog)?;
        let extension = definitions
            .value("Settings", "MapFileExtension")
            .unwrap_or("map");
        if extension.is_empty() || !extension.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Err("[Settings] MapFileExtension must be a plain file extension".into());
        }

        let mut modes = Vec::new();
        let mut mode_names = BTreeSet::new();
        for (_, name) in catalog.entries("GameModes") {
            let Some(teams) = supported_mode(&catalog, name, options) else {
                continue;
            };
            if name.is_empty() || !mode_names.insert(name.to_ascii_lowercase()) {
                continue;
            }
            let Some(mode) = read_mode(root, &catalog, name, options, teams)? else {
                continue;
            };
            modes.push(mode);
        }
        let mode_names: BTreeMap<_, _> = modes
            .iter()
            .map(|mode| (mode.name.to_ascii_lowercase(), mode))
            .collect();
        let mut maps = Vec::new();
        for (_, name) in catalog.entries("MultiMaps") {
            if name.is_empty() || unsupported(&catalog, name, false) {
                continue;
            }
            let map_path = resolve_file(root, &format!("{name}.{extension}"))?;
            let Some(map_path) = map_path else { continue };
            let memberships = catalog.value(name, "GameModes").unwrap_or("Default");
            let game_modes: Vec<String> = memberships
                .split(',')
                .map(str::trim)
                .flat_map(|name| {
                    catalog
                        .value("GameModeAliases", name)
                        .unwrap_or(name)
                        .split(',')
                })
                .filter_map(|name| mode_names.get(&name.trim().to_ascii_lowercase()))
                // A map can override ForceNoTeams. The shell only has a
                // mode-wide switch, so omit a conflicting membership.
                .filter(|mode| {
                    !mode.teams.force_no_teams || catalog.value(name, "ForceNoTeams").is_none()
                })
                .map(|mode| mode.name.clone())
                .collect();
            if game_modes.is_empty() {
                continue;
            }
            let (Ok(min_players), Ok(max_players)) = (
                player_count(
                    &catalog,
                    name,
                    &["ClientMinPlayer", "MinPlayers", "MinPlayer"],
                ),
                player_count(
                    &catalog,
                    name,
                    &["ClientMaxPlayer", "MaxPlayers", "MaxPlayer"],
                ),
            ) else {
                continue;
            };
            if min_players
                .zip(max_players)
                .is_some_and(|(min, max)| min > max)
                || catalog.enabled(name, "EnforceMinPlayers")
                    && min_players.is_none_or(|min| min > 2)
            {
                continue;
            }
            maps.push(ClientMap {
                file_name: relative_file_name(root, &map_path)?,
                display_name: catalog
                    .value(name, "Description")
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned),
                game_modes,
                min_players,
                max_players,
            });
        }
        self.maps = maps;
        self.modes = modes;
        Ok(true)
    }
}

fn theme_entry(value: &str) -> Option<(&str, &str)> {
    let (name, path) = value.split_once(',')?;
    let name = name.trim();
    (!name.is_empty()).then_some((name, path.trim()))
}

fn selected_theme_dir<'a>(root: &Path, definitions: &'a ClientIni) -> Option<&'a str> {
    // Client theme catalog: [Themes] lists name,directory pairs. The user's
    // Theme defaults to entry 0.
    let settings_file = definitions
        .value("Settings", "SettingsFile")
        .unwrap_or("Settings.ini");
    let settings = resolve_file(root, settings_file)
        .ok()
        .flatten()
        .and_then(|path| ClientIni::read(&path).ok());
    let selected = settings
        .as_ref()
        .and_then(|ini| ini.value("MultiPlayer", "Theme"))
        .and_then(|selection| {
            definitions
                .entries("Themes")
                .iter()
                .filter_map(|(_, value)| theme_entry(value))
                .find(|(name, _)| *name == selection)
                // Older packages store the numbered entry in Theme.
                .or_else(|| {
                    let index = selection.parse::<u32>().ok()?;
                    theme_entry(definitions.value("Themes", &index.to_string())?)
                })
        });
    selected
        .or_else(|| definitions.value("Themes", "0").and_then(theme_entry))
        .map(|(_, directory)| directory)
        .filter(|directory| !directory.is_empty())
}

fn theme_file(root: &Path, directory: Option<&str>, name: &str) -> Result<Option<PathBuf>, String> {
    // Startup.cs and GameClass.cs search the chosen resource directory
    // before the base Resources. Theme directories can end in a separator.
    path_parts(name)?;
    if let Some(directory) = directory {
        let directory = directory.trim_end_matches(['/', '\\']);
        if let Some(path) = resolve_file(root, &format!("Resources/{directory}/{name}"))? {
            return Ok(Some(path));
        }
    }
    resolve_file(root, &format!("Resources/{name}"))
}

fn read_theme(root: &Path, directory: Option<&str>) -> ClientTheme {
    let resource = |name: &str| theme_file(root, directory, name).ok().flatten();
    // GameLobbyBase.Initialize loads gamelobbybg.png before loading the
    // window's INI. INItializableWindow reads the named theme INI first.
    let skirmish = resource("SkirmishLobby.ini").and_then(|path| ClientIni::read(&path).ok());
    let background = skirmish
        .as_ref()
        .and_then(|ini| ini.value("SkirmishLobby", "BackgroundTexture"))
        .unwrap_or("gamelobbybg.png");
    ClientTheme {
        startup_splash: resource("splashScreen.png"),
        skirmish_background: resource(background),
    }
}

fn game_options(root: &Path, directory: Option<&str>) -> ClientIni {
    theme_file(root, directory, "GameOptions.ini")
        .ok()
        .flatten()
        .and_then(|path| ClientIni::read(&path).ok())
        .unwrap_or_default()
}

/// GameColorIndex is the fourth field of each client [MPColors] row.
/// Only a complete zero-based set identifies a contiguous player palette.
/// Row order and translated colour names carry no meaning here.
pub fn contiguous_player_colors(root: &Path) -> Option<u8> {
    let root = canonical(root).ok()?;
    let path = resolve_file(&root, "Resources/ClientDefinitions.ini").ok()??;
    let definitions = ClientIni::read(&path).ok()?;
    let options = game_options(&root, selected_theme_dir(&root, &definitions));
    let rows = options.entries("MPColors");
    let count = u8::try_from(rows.len()).ok()?;
    let mut seen = BTreeSet::new();
    for (_, value) in rows {
        let mut fields = value.split(',').map(str::trim);
        for _ in 0..3 {
            fields.next()?.parse::<u8>().ok()?;
        }
        let index = fields.next()?.parse::<u8>().ok()?;
        if fields.next().is_some() || index >= count || !seen.insert(index) {
            return None;
        }
    }
    (count != 0).then_some(count)
}

fn lobby(ini: &ClientIni) -> Option<&'static str> {
    ["SkirmishLobby", "GameLobby", "MultiplayerGameLobby"]
        .into_iter()
        .find(|section| {
            ini.value(section, "CheckBoxes").is_some() || ini.value(section, "DropDowns").is_some()
        })
}

/// Collect the map-code INI files enabled by default in `GameOptions.ini` for
/// Skirmish matches (such as a default-checked `chkStolenTech` -> `Stolen Tech.ini`),
/// and the disabling choice of a `Superweapons` map-code dropdown.
/// Missing, unreadable or escaping paths are skipped rather than blocking load.
fn read_default_option_code(
    root: &Path,
    ini: &ClientIni,
    unchecked: &[(String, String)],
) -> (Vec<PathBuf>, Option<PathBuf>) {
    let Some(lobby) = lobby(ini) else {
        return (Vec::new(), None);
    };
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    let mut superweapon_disabled_code = None;
    let mut push_code = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(Some(resolved)) = resolve_file(root, trimmed)
            && seen.insert(resolved.clone())
        {
            paths.push(resolved);
        }
    };
    if let Some(checkboxes) = ini.value(lobby, "CheckBoxes") {
        for name in checkboxes
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if unchecked
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(name))
            {
                continue;
            }
            if ini.value(name, "Checked").is_some_and(|value| {
                ["true", "yes", "1", "on"]
                    .iter()
                    .any(|v| value.eq_ignore_ascii_case(v))
            }) && let Some(custom) = ini.value(name, "CustomIniPath")
            {
                push_code(custom);
            }
        }
    }
    if let Some(dropdowns) = ini.value(lobby, "DropDowns") {
        for name in dropdowns
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !ini
                .value(name, "DataWriteMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("MapCode"))
            {
                continue;
            }
            // DefaultIndex counts empty choices too. A blank choice applies
            // no extra map code and must not shift the choices after it.
            let Some(items) = ini.value(name, "Items") else {
                continue;
            };
            if let Ok(index) = ini
                .value(name, "DefaultIndex")
                .unwrap_or("0")
                .parse::<usize>()
                && let Some(item) = items.split(',').nth(index)
            {
                push_code(item);
            }
            if ini
                .value(name, "OptionName")
                .is_some_and(|option| option.eq_ignore_ascii_case("Superweapons"))
                && let Some(last) = items.rsplit(',').next().map(str::trim)
                && !last.is_empty()
                && let Ok(Some(resolved)) = resolve_file(root, last)
            {
                superweapon_disabled_code = Some(resolved);
            }
        }
    }
    (paths, superweapon_disabled_code)
}

// Missing explicitly named code omits the mode. A missing implicit default
// remains None, as the client's IniFile constructor reads it as an empty file.
fn read_mode(
    root: &Path,
    ini: &ClientIni,
    name: &str,
    options: &ClientIni,
    teams: ClientTeamRules,
) -> Result<Option<ClientMode>, String> {
    let map_code = if let Some(legacy) = ini
        .value(name, "CustomIniPath")
        .filter(|value| !value.is_empty())
    {
        match resolve_file(root, legacy)? {
            Some(path) => Some(path),
            None => {
                let parts = path_parts(legacy)?;
                if parts.len() != 2 || !parts[0].eq_ignore_ascii_case("INI") {
                    return Ok(None);
                }
                let Some(path) = resolve_file(root, &format!("INI/Map Code/{}", parts[1]))? else {
                    return Ok(None);
                };
                Some(path)
            }
        }
    } else {
        let explicit = ini
            .value(name, "MapCodeIniName")
            .filter(|value| !value.is_empty());
        let default = format!("{name}.ini");
        let code_name = explicit.unwrap_or(&default);
        // Validate before prefixing, so an absolute path cannot become relative.
        path_parts(code_name)?;
        let code = resolve_file(root, &format!("INI/Map Code/{code_name}"))?;
        if explicit.is_some() && code.is_none() {
            return Ok(None);
        }
        code
    };
    Ok(Some(ClientMode {
        name: name.to_owned(),
        map_code,
        teams,
        option_code: ini
            .value(name, "ForcedOptions")
            .filter(|key| !key.is_empty())
            .map(|key| read_default_option_code(root, options, ini.entries(key)).0),
    }))
}

/// Only admit forced checkboxes we can honor both in the lobby and at launch.
/// Use the control's SpawnIniOption, not its display text or a mod-specific ID.
fn supported_mode(ini: &ClientIni, name: &str, options: &ClientIni) -> Option<ClientTeamRules> {
    if unsupported(ini, name, true) {
        return None;
    }
    let force_no_teams = match ini
        .value(name, "ForceNoTeams")
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "yes" | "true" | "1" => true,
        "" | "no" | "false" | "0" => false,
        _ => return None,
    };
    let mut teams = ClientTeamRules {
        force_no_teams,
        ..Default::default()
    };
    let Some(section) = ini.value(name, "ForcedOptions").filter(|s| !s.is_empty()) else {
        return Some(teams);
    };
    let entries = ini.entries(section);
    if !teams.force_no_teams || entries.is_empty() || entries.len() > 2 {
        return None;
    }
    let controls = options.value(lobby(options)?, "CheckBoxes")?;
    for (key, value) in entries {
        if !controls
            .split(',')
            .any(|s| s.trim().eq_ignore_ascii_case(key))
            || !matches!(value.to_ascii_lowercase().as_str(), "false" | "no" | "0")
        {
            return None;
        }
        match options
            .value(key, "SpawnIniOption")?
            .to_ascii_lowercase()
            .as_str()
        {
            "buildoffally" => teams.disable_build_off_ally = true,
            "alliesallowed" => teams.disable_ingame_allying = true,
            _ => return None,
        }
    }
    Some(teams)
}

fn unsupported(ini: &ClientIni, section: &str, mode: bool) -> bool {
    let has = |key| {
        ini.value(section, key)
            .is_some_and(|value| !value.is_empty())
    };
    if [
        "ForcedSpawnIniOptions",
        "BaseSection",
        "AllowedStartingLocations",
        "DisallowedPlayerSides",
        "DisallowedHumanPlayerSides",
        "DisallowedComputerPlayerSides",
        "RandomizedMapCodeIniNames",
        "ExtraIniName",
        "MinPlayersOverride",
        "MaxPlayersOverride",
        "CoopDifficultyLevel",
        "Bases",
    ]
    .iter()
    .any(|key| has(key))
        || [
            "MultiplayerOnly",
            "ClientMultiplayerOnly",
            "HumanPlayersOnly",
            "IsCoopMission",
            "ForceRandomStartLocations",
            "UseDifficultyDropDown",
        ]
        .iter()
        .any(|key| ini.enabled(section, key))
        || ["Credits", "UnitCount", "NeutralColor", "SpecialColor"]
            .iter()
            .any(|key| {
                ini.value(section, key)
                    .is_some_and(|value| !value.is_empty() && value != "-1")
            })
    {
        return true;
    }
    if !mode
        && (has("CustomIniPath") || has("ForcedOptions") || ini.enabled(section, "ForceNoTeams"))
    {
        return true;
    }
    mode && (ini.enabled(section, "EnforceMinPlayers")
        || !ini
            .entries(&format!("{section}ForcedSpawnIniOptions"))
            .is_empty())
}

fn player_count(ini: &ClientIni, section: &str, keys: &[&str]) -> Result<Option<u8>, ()> {
    keys.iter()
        .find_map(|key| ini.value(section, key))
        .map(|value| value.parse::<u8>().map_err(|_| ()))
        .transpose()
}

fn path_parts(name: &str) -> Result<Vec<&str>, String> {
    let parts: Vec<_> = name.split(['/', '\\']).collect();
    if name.len() > MAX_LINE_BYTES
        || parts.iter().any(|part| {
            part.is_empty()
                || matches!(*part, "." | "..")
                || part.contains(':')
                || part.chars().any(char::is_control)
        })
    {
        return Err(format!(
            "Client path must stay inside the selected folder: {name:?}"
        ));
    }
    Ok(parts)
}

fn relative_file_name(root: &Path, path: &Path) -> Result<String, String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "Map is outside the selected folder")?;
    relative
        .components()
        .map(|part| {
            part.as_os_str()
                .to_str()
                .ok_or("Client map path is not UTF-8")
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join("/"))
        .map_err(str::to_owned)
}

/// Resolve a launcher's relative file, preserving its caller's root spelling.
pub fn resolve_client_file(root: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    let base = canonical(root)?;
    let Some(path) = resolve_file(&base, name)? else {
        return Ok(None);
    };
    Ok(Some(root.join(relative_file_name(&base, &path)?)))
}

impl ClientInstall {
    pub fn loose_campaign(&self, name: &str) -> Option<&ClientCampaign> {
        let name = name.replace('\\', "/");
        self.campaigns
            .as_ref()?
            .iter()
            .find(|row| row.loose_scenario && row.scenario.eq_ignore_ascii_case(&name))
    }
}

impl ClientCampaign {
    pub fn loose_path(&self, root: &Path) -> Result<PathBuf, String> {
        match resolve_client_file(root, &self.scenario)? {
            Some(path) if path == root.join(&self.scenario) => Ok(path),
            _ => Err(format!(
                "Launcher mission map {} has moved or is missing from the mod",
                self.scenario
            )),
        }
    }
}

/// Resolve every component case-insensitively, checking symlinks before
/// descending. The returned spelling is the actual file, not the request.
fn resolve_file(root: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    let mut path = root.to_owned();
    for part in path_parts(name)? {
        let Some(found) = case_insensitive_path::find(&path, part) else {
            return Ok(None);
        };
        path = canonical(&found)?;
        if !path.starts_with(root) {
            return Err(format!(
                "Client path resolves outside the selected folder: {name}"
            ));
        }
    }
    Ok(file_system::is_file(&path).then_some(path))
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        file_system::canonicalize(path)
            .map_err(|error| format!("Cannot resolve {}: {error}", path.display()))
    }
    // The browser's in-memory filesystem has no symlinks. All child segments
    // have already been validated; this also builds without wasm-net.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        Ok(path.to_path_buf())
    }
}

/// A bounded reader for the client's metadata syntax. Row order is retained;
/// repeated keys replace their value without changing that order.
#[derive(Default)]
struct ClientIni(BTreeMap<String, ClientSection>);

#[derive(Default)]
struct ClientSection {
    entries: Vec<(String, String)>,
    positions: BTreeMap<String, usize>,
}

impl ClientIni {
    fn read(path: &Path) -> Result<Self, String> {
        let bytes = crate::util::content_crypt::read_bounded(path, MAX_INI_BYTES as u64).map_err(
            |error| {
                if error.kind() == std::io::ErrorKind::FileTooLarge {
                    format!("Client catalog exceeds 4 MiB: {}", path.display())
                } else {
                    format!("Cannot read {}: {error}", path.display())
                }
            },
        )?;
        let text = String::from_utf8_lossy(&bytes);
        let mut ini = Self::default();
        let mut section = String::new();
        let mut count = 0;
        for line in text.trim_start_matches('\u{feff}').lines() {
            if line.len() > MAX_LINE_BYTES {
                return Err(format!(
                    "Client catalog line exceeds 4096 bytes: {}",
                    path.display()
                ));
            }
            let line = line.split(';').next().unwrap_or_default().trim();
            if let Some(header) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                section = header.trim().to_ascii_lowercase();
                if ini.0.len() >= MAX_ENTRIES && !ini.0.contains_key(&section) {
                    return Err(format!(
                        "Client catalog has too many sections: {}",
                        path.display()
                    ));
                }
                ini.0.entry(section.clone()).or_default();
            } else if let Some((key, value)) = line.split_once('=') {
                count += 1;
                if count > MAX_ENTRIES {
                    return Err(format!(
                        "Client catalog has too many entries: {}",
                        path.display()
                    ));
                }
                let section = ini.0.entry(section.clone()).or_default();
                let key = key.trim();
                let value = value.trim().to_owned();
                let lookup = key.to_ascii_lowercase();
                if let Some(index) = section.positions.get(&lookup).copied() {
                    section.entries[index].1 = value;
                } else {
                    section.positions.insert(lookup, section.entries.len());
                    section.entries.push((key.to_owned(), value));
                }
            }
        }
        Ok(ini)
    }

    fn section(&self, name: &str) -> Option<&ClientSection> {
        self.0.get(&name.to_ascii_lowercase())
    }

    fn entries(&self, section: &str) -> &[(String, String)] {
        self.section(section)
            .map(|section| section.entries.as_slice())
            .unwrap_or_default()
    }

    fn value(&self, section: &str, key: &str) -> Option<&str> {
        let section = self.section(section)?;
        let position = *section.positions.get(&key.to_ascii_lowercase())?;
        Some(&section.entries[position].1)
    }

    fn enabled(&self, section: &str, key: &str) -> bool {
        self.value(section, key).is_some_and(|value| {
            !matches!(
                value.to_ascii_lowercase().as_str(),
                "" | "no" | "false" | "0"
            )
        })
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::test_support::TestDirectory;

    #[test]
    fn campaign_buttons_keep_battle_order_headers_and_nested_map_spelling_without_skirmish() {
        let dir = TestDirectory::new("client-campaign-buttons");
        for name in ["Resources/Blue", "INI", "Maps/Story"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        let write = |path, text| std::fs::write(dir.path().join(path), text).unwrap();
        write(
            "Resources/ClientDefinitions.ini",
            "[Settings]\nMPMapsPath=missing.ini\nBattleFSFileName2=Bonus.ini\nBattleFSFileName=First.ini\n[Themes]\n0=Default,Blue/\n",
        );
        write(
            "Resources/Blue/MainMenu.ini",
            "[btnNewCampaign]\nText=Story\n[btnNewCampaign2]\nText=Extras\n",
        );
        write(
            "INI/First.ini",
            "[Battles]\nA=Heading\nB=Zeta\nC=Alpha\n[Heading]\nDescription=First group\n[Zeta]\nDescription=Café\nScenario=maps\\story\\first.map\nCD=2\nFinalMovie=ENDING\nBuildOffAlly=yes\n[Alpha]\nScenario=PACKED.MAP\n[Unlisted]\nScenario=other.map\n",
        );
        write("Maps/Story/First.MAP", "[Basic]\n");
        write(
            "INI/Bonus.ini",
            "[Battles]\n0=Zeta\n[Zeta]\nDescription=Bonus\nScenario=BONUS.MAP\n",
        );
        let install = ClientInstall::read(dir.path()).unwrap().unwrap();
        assert!(install.maps.is_empty());
        let rows = install.campaigns.unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| (row.id.as_str(), row.chapter.as_str(), row.group.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Zeta", "Story", "First group"),
                ("Alpha", "Story", "First group"),
                ("Zeta", "Extras", "")
            ]
        );
        assert_eq!(rows[0].description, "Café");
        assert_eq!(rows[0].scenario, "Maps/Story/First.MAP");
        assert_eq!(rows[0].cd, 2);
        assert_eq!(rows[0].final_movie, "ENDING");
        assert!(rows[0].enabled && rows[0].build_off_ally);
        assert_eq!(rows[1].scenario, "PACKED.MAP");
    }

    #[test]
    fn chapter_buttons_read_only_the_selected_lists_and_keep_unavailable_missions_disabled() {
        let dir = TestDirectory::new("client-story-chapters");
        for name in ["Resources", "Menus"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        let write = |path, text| std::fs::write(dir.path().join(path), text).unwrap();
        write(
            "Resources/ClientDefinitions.ini",
            "[Settings]\nBattleFSFileName=\n",
        );
        write(
            "Resources/CampaignStory.ini",
            "[ChapterButtons]\n0=Introduction,menus/one.ini,map.png\n1= ,menus/two.ini\n[CampaignGroups]\n0=T,Training,icon.png\n",
        );
        write(
            "Resources/CampaignStory-ignored-example.ini",
            "[ChapterButtons]\n0=Unused,menus/stale.ini\n",
        );
        write(
            "Menus/One.ini",
            "[Battles]\n0=Learn\n[Learn]\nScenario=LEARN.MAP\nGroup=T\nNoDifficulty=yes\n",
        );
        write(
            "Menus/Two.ini",
            "[Battles]\n0=Locked\n1=Escape\n2=Missing\n[Locked]\nScenario=OFF.MAP\nEnabled=no\nGroup=Other\n[Escape]\nScenario=../outside.map\n[Missing]\nScenario=maps/missing.map\n",
        );
        let rows = ClientInstall::read(dir.path())
            .unwrap()
            .unwrap()
            .campaigns
            .unwrap();
        assert_eq!(rows[0].chapter, "Introduction");
        assert_eq!(rows[0].group, "Training");
        assert!(rows[0].enabled && rows[0].no_difficulty);
        assert_eq!(rows[1].chapter, "Chapter 2");
        assert_eq!(rows[1].group, "Other");
        assert!(!rows[1].enabled);
        assert!(rows.iter().skip(2).all(|row| !row.enabled));
        assert!(rows.iter().all(|row| !row.scenario.contains("..")));
        write("Resources/CampaignStory.ini", "[ChapterButtons]\n");
        assert_eq!(
            ClientInstall::read(dir.path()).unwrap().unwrap().campaigns,
            Some(vec![])
        );
    }

    #[test]
    fn resource_dlls_follow_the_selected_launcher_arguments_without_a_map_catalog() {
        let dir = TestDirectory::new("resource-dll-launcher");
        let resources = dir.path().join("Resources");
        std::fs::create_dir(&resources).unwrap();
        let selected = |settings| {
            std::fs::write(resources.join("ClientDefinitions.ini"), settings).unwrap();
            ClientInstall::read_with_resource_dlls(dir.path())
                .unwrap()
                .1
        };
        let direct = selected(
            "[Settings]\nGameExecutableNames=Syringe.exe\nExtraCommandLineParams=-i=pl*y?.dll -i=second.dll \"gamemd.exe\" -i=unused.dll\n",
        );
        assert_eq!(direct.host_for("PLAY1.DLL"), Some("gamemd.exe"));
        assert_eq!(direct.host_for("play.dll"), Some("gamemd.exe"));
        assert_eq!(direct.host_for("second.dll"), Some("gamemd.exe"));
        assert_eq!(direct.host_for("unused.dll"), None);
        let wrapped = selected(
            "[Settings]\nGameLauncherExecutableName=Syringe.exe\nGameExecutableNames=gamemd.exe\nExtraCommandLineParams=-i=unused.dll\n",
        );
        assert_eq!(wrapped.host_for("other.dll"), Some("gamemd.exe"));
    }

    #[test]
    fn a_direct_or_unrelated_launcher_skips_the_loose_folders_dlls() {
        let dir = TestDirectory::new("resource-dll-unrelated-launcher");
        let read = || {
            ClientInstall::read_with_resource_dlls(dir.path())
                .unwrap()
                .1
        };
        assert_eq!(read().host_for("part.dll"), Some("gamemd.exe"));
        let resources = dir.path().join("Resources");
        std::fs::create_dir(&resources).unwrap();
        let definitions = resources.join("ClientDefinitions.ini");
        std::fs::write(&definitions, "[Settings]\nMapFileExtension=map\n").unwrap();
        assert_eq!(read().host_for("part.dll"), None);
        std::fs::write(
            &definitions,
            "[Settings]\nGameLauncherExecutableName=other.exe\nGameExecutableNames=gamemd.exe\n",
        )
        .unwrap();
        assert_eq!(read().host_for("part.dll"), None);
        std::fs::write(
            &definitions,
            "[Settings]\nGameLauncherExecutableName=Syringe.exe\nGameExecutableNames=other.exe\n",
        )
        .unwrap();
        assert_eq!(read().host_for("part.dll"), None);
    }

    #[test]
    fn invalid_theme_background_does_not_reject_a_valid_map() {
        let dir = TestDirectory::new("client-theme-invalid");
        let resources = dir.path().join("Resources");
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::create_dir_all(dir.path().join("INI")).unwrap();
        std::fs::write(
            resources.join("ClientDefinitions.ini"),
            "[Themes]\n0=Default,\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("INI/MPMaps.ini"),
            "[GameModes]\n0=Default\n[MultiMaps]\n0=Arena\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("Arena.map"), []).unwrap();
        std::fs::write(dir.path().join("outside.png"), []).unwrap();
        std::fs::write(
            resources.join("SkirmishLobby.ini"),
            "[SkirmishLobby]\nBackgroundTexture=../outside.png\n",
        )
        .unwrap();

        let install = ClientInstall::read(dir.path()).unwrap().unwrap();
        assert_eq!(install.theme.skirmish_background, None);
        assert_eq!(install.maps[0].file_name, "Arena.map");
    }

    #[test]
    fn client_metadata_resolves_real_spelling_and_plain_modes() {
        let dir = TestDirectory::new("client-install");
        for name in ["rEsOuRcEs", "INI/Map Code", "Maps/Sub"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        std::fs::write(
            dir.path().join("rEsOuRcEs/ClientDefinitions.INI"),
            "[Settings]\nMPMapsPath=ini/maps.ini\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("INI/Maps.ini"), "[GameModes]\n0=Plain\n1=Modern\n2=Locked\n3=Online\n4=Literal\n[Plain]\nCustomIniPath=INI\\Plain.ini\n[Modern]\nMapCodeIniName=modern.ini\n[Literal]\nCustomIniPath=INI\\Literal.ini\n[Locked]\nForcedOptions=Locks\n[Online]\nMultiplayerOnly=yes\n[MultiMaps]\n0=maps\\sub\\alpha\n1=maps\\sub\\locked\n2=maps\\sub\\missing\n[maps\\sub\\alpha]\nDescription=Alpha\nGameModes=Plain,Modern,Locked,Online\nMinPlayers=1\nMaxPlayers=4\n[maps\\sub\\locked]\nGameModes=Plain\nForcedOptions=Locks\n").unwrap();
        for name in [
            "INI/Map Code/Plain.ini",
            "INI/Map Code/Modern.ini",
            "INI/Literal.ini",
            "INI/Map Code/Literal.ini",
            "Maps/Sub/Alpha.MAP",
            "Maps/Sub/Locked.map",
        ] {
            std::fs::write(dir.path().join(name), "[General]\n").unwrap();
        }
        let install = ClientInstall::read(dir.path()).unwrap().unwrap();
        assert_eq!(
            install
                .modes
                .iter()
                .map(|mode| mode.name.as_str())
                .collect::<Vec<_>>(),
            ["Plain", "Modern", "Literal"]
        );
        assert_eq!(
            install.modes[0].map_code,
            Some(canonical(&dir.path().join("INI/Map Code/Plain.ini")).unwrap())
        );
        assert_eq!(
            install.modes[1].map_code,
            Some(canonical(&dir.path().join("INI/Map Code/Modern.ini")).unwrap())
        );
        assert_eq!(
            install.modes[2].map_code,
            Some(canonical(&dir.path().join("INI/Literal.ini")).unwrap())
        );
        assert_eq!(
            install.maps,
            [ClientMap {
                file_name: "Maps/Sub/Alpha.MAP".into(),
                display_name: Some("Alpha".into()),
                game_modes: vec!["Plain".into(), "Modern".into()],
                min_players: Some(1),
                max_players: Some(4)
            }]
        );
    }

    #[test]
    fn unavailable_and_escaping_client_files_are_not_imported() {
        let dir = TestDirectory::new("client-invalid");
        assert_eq!(ClientInstall::read(dir.path()).unwrap(), None);
        std::fs::create_dir_all(dir.path().join("Resources")).unwrap();
        let definitions = dir.path().join("Resources/ClientDefinitions.ini");
        let assert_no_catalog = || {
            let client = ClientInstall::read(dir.path()).unwrap().unwrap();
            assert!(client.maps.is_empty() && client.modes.is_empty());
            assert!(client.campaigns.is_none());
        };
        std::fs::write(&definitions, "[Settings]\nMPMapsPath=missing.ini\n").unwrap();
        assert_no_catalog();
        std::fs::write(&definitions, "[Settings]\nMPMapsPath=../outside.ini\n").unwrap();
        assert_no_catalog();
        #[cfg(unix)]
        {
            let outside = TestDirectory::new("client-outside");
            std::fs::write(outside.path().join("maps.ini"), "[GameModes]\n0=External\n").unwrap();
            std::os::unix::fs::symlink(
                outside.path().join("maps.ini"),
                dir.path().join("escape.ini"),
            )
            .unwrap();
            std::fs::write(&definitions, "[Settings]\nMPMapsPath=escape.ini\n").unwrap();
            assert_no_catalog();
        }
    }

    #[test]
    fn skirmish_game_options_collect_checked_and_default_map_code_inis() {
        let dir = TestDirectory::new("client-game-options");
        for name in ["Resources", "INI/Game Options"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        std::fs::write(
            dir.path().join("Resources/ClientDefinitions.ini"),
            "[Settings]\nMPMapsPath=INI\\MPMaps.ini\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("INI/MPMaps.ini"), "[GameModes]\n").unwrap();
        std::fs::write(
            dir.path().join("Resources/GameOptions.ini"),
            "[SkirmishLobby]\n\
             CheckBoxes=chkStolenTech,chkDisabled,chkEscape,chkInvalid,chkStolenTech\n\
             DropDowns=cmbOre,cmbIgnored,cmbInvalid\n\
             [chkStolenTech]\nChecked=True\nCustomIniPath=INI\\Game Options\\Stolen Tech.ini\n\
             [chkDisabled]\nChecked=False\nCustomIniPath=INI\\Game Options\\Disabled.ini\n\
             [chkInvalid]\nChecked=invalid\nCustomIniPath=INI\\Game Options\\Disabled.ini\n\
             [cmbInvalid]\nDataWriteMode=MapCode\nDefaultIndex=-1\nItems=INI\\Game Options\\Ore0.ini\n\
             [chkEscape]\nChecked=True\nCustomIniPath=..\\outside.ini\n\
             [cmbOre]\nDataWriteMode=MapCode\nDefaultIndex=1\n\
             Items=INI\\Game Options\\Ore0.ini,INI\\Game Options\\Ore1.ini\n\
             [cmbIgnored]\nDataWriteMode=String\nDefaultIndex=0\nItems=10000\n",
        )
        .unwrap();
        for name in [
            "INI/Game Options/Stolen Tech.ini",
            "INI/Game Options/Disabled.ini",
            "INI/Game Options/Ore0.ini",
            "INI/Game Options/Ore1.ini",
        ] {
            std::fs::write(dir.path().join(name), "[General]\n").unwrap();
        }

        let install = ClientInstall::read(dir.path()).unwrap().unwrap();
        assert_eq!(
            install.default_option_code,
            vec![
                canonical(&dir.path().join("INI/Game Options/Stolen Tech.ini")).unwrap(),
                canonical(&dir.path().join("INI/Game Options/Ore1.ini")).unwrap(),
            ]
        );
    }

    #[test]
    fn map_code_indices_include_empty_choices() {
        let dir = TestDirectory::new("client-blank-map-code");
        std::fs::create_dir_all(dir.path().join("Resources")).unwrap();
        std::fs::write(
            dir.path().join("Resources/GameOptions.ini"),
            "[SkirmishLobby]\nDropDowns=Other,Super\n\
             [Other]\nDataWriteMode=MapCode\nDefaultIndex=0\nItems=,Extra.ini\n\
             [Super]\nOptionName=Superweapons\nDataWriteMode=MapCode\n\
             DefaultIndex=1\nItems=,All.ini,None.ini\n",
        )
        .unwrap();
        for file in ["Extra.ini", "All.ini", "None.ini"] {
            std::fs::write(dir.path().join(file), "[Building]\nTechLevel=10\n").unwrap();
        }
        let root = canonical(dir.path()).unwrap();
        let (defaults, disabled) = read_default_option_code(&root, &game_options(&root, None), &[]);
        assert_eq!(defaults, vec![root.join("All.ini")]);
        assert_eq!(disabled, Some(root.join("None.ini")));
    }

    #[test]
    fn superweapons_map_code_dropdown_keeps_its_disabling_item() {
        let dir = TestDirectory::new("client-superweapons-option");
        for name in ["Resources", "INI/Game Options"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        std::fs::write(
            dir.path().join("Resources/ClientDefinitions.ini"),
            "[Settings]\nMPMapsPath=INI\\MPMaps.ini\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("INI/MPMaps.ini"), "[GameModes]\n").unwrap();
        std::fs::write(
            dir.path().join("Resources/GameOptions.ini"),
            "[SkirmishLobby]\nDropDowns=cmbSuperweapons\n\
             [cmbSuperweapons]\nOptionName=Superweapons\nDataWriteMode=MapCode\n\
             DefaultIndex=0\nItems=INI\\Game Options\\Super All.ini,INI\\Game Options\\Super Minor.ini,INI\\Game Options\\Super None.ini\n",
        )
        .unwrap();
        for name in [
            "INI/Game Options/Super All.ini",
            "INI/Game Options/Super Minor.ini",
            "INI/Game Options/Super None.ini",
        ] {
            std::fs::write(dir.path().join(name), "[Building]\nTechLevel=10\n").unwrap();
        }

        let install = ClientInstall::read(dir.path()).unwrap().unwrap();
        assert_eq!(
            install.default_option_code,
            vec![canonical(&dir.path().join("INI/Game Options/Super All.ini")).unwrap()]
        );
        assert_eq!(
            install.superweapon_disabled_code,
            Some(canonical(&dir.path().join("INI/Game Options/Super None.ini")).unwrap())
        );
    }
}

impl ClientInstall {
    // read-only diagnostic: list declared launcher modes rejected by the
    // shared mode capability check. declaration order and original
    // spelling are preserved; empty names and ascii case-insensitive duplicates
    // are skipped. no new policy lists are introduced.
    pub fn unsupported_mode_names(root: &Path) -> Result<Vec<String>, String> {
        // unsafe root path propagates as an error
        let root = canonical(root)?;

        // missing client definitions means an empty list; errors propagate
        let Some(definitions_path) = resolve_file(&root, "Resources/ClientDefinitions.ini")? else {
            return Ok(Vec::new());
        };
        let definitions = ClientIni::read(&definitions_path)?;

        // mirror the existing catalog-name policy: empty mpmaps path uses the default
        let catalog_name = definitions
            .value("Settings", "MPMapsPath")
            .filter(|name| !name.is_empty());

        // missing default catalog means an empty list; an explicitly configured
        // missing catalog is an error; resolve_file errors propagate
        let Some(catalog_path) = resolve_file(&root, catalog_name.unwrap_or("INI/MPMaps.ini"))?
        else {
            return match catalog_name {
                Some(name) => Err(format!("Client map catalog is unavailable: {name}")),
                None => Ok(Vec::new()),
            };
        };
        let catalog = ClientIni::read(&catalog_path)?;

        let options = game_options(&root, selected_theme_dir(&root, &definitions));
        // duplicate tracking only; the returned vec keeps declaration order
        let mut seen = BTreeSet::new();
        let mut modes: Vec<String> = Vec::new();
        // game modes rows are (row key, mode name); the value is the mode name
        for (_row_key, name) in catalog.entries("GameModes") {
            if name.trim().is_empty() {
                continue;
            }
            // use the same mode admission as the catalog
            if supported_mode(&catalog, name, &options).is_none()
                && seen.insert(name.to_ascii_lowercase())
            {
                modes.push(name.clone());
            }
        }
        Ok(modes)
    }
}

#[cfg(all(test, tests_assets))]
#[path = "unsupported_mode_tests.rs"]
mod unsupported_mode_tests;
