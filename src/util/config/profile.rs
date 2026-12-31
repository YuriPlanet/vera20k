//! Startup reads only its own keys. Other sections may contain native, non-UTF-8
//! bytes. Do not decode or reserialize them when changing the game folder.
use super::*;
use crate::util::{
    case_insensitive_path::find,
    file_system as fs,
    ini_writer::{self, set_ini_values},
};

pub const FILENAME: &str = "VERA.INI";

pub fn profile_path(directory: &Path) -> PathBuf {
    find(directory, FILENAME).unwrap_or_else(|| directory.join(FILENAME))
}

pub(super) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context(ConfigFileError::read(path)),
    }
}

/// A value is literal (including Windows backslashes). Quotes protect semicolons
/// and leading/trailing spaces. Never let a folder or player name add another key.
pub fn ini_value(value: &str) -> std::io::Result<String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid line break or NUL in setting",
        ));
    }
    Ok(
        if value.contains(';') || value.starts_with('"') || value.trim() != value {
            format!("\"{value}\"")
        } else {
            value.to_owned()
        },
    )
}

/// In `[MultiMod]`: the list goes with the mod in `[Paths] Mod`. Lists from
/// when mixing mods was an experimental option lack it, and versions from then
/// drop it when they save a list of their own.
const FOLLOWS_MOD: &str = "FollowsMod";
/// `[VERA]`'s switch of that option, beside `ExperimentalMaster`.
const OLD_SWITCH: &str = "MultiModMode";

/// `bytes` with `folders`, each written by [`ini_value`], as the mods to play
/// next in load order; none is the original game. `[Paths] Mod` names the
/// first, so an older version or a launcher finds a mod it can play, and
/// `[MultiMod]` lists two or more.
pub fn write_mod_order(bytes: &[u8], folders: &[String]) -> Vec<u8> {
    let first = folders.first().map_or("", String::as_str);
    let named = StartupIni::new(bytes).get("Paths", "Mod");
    let same = named.is_ok_and(|named| {
        ini_value(named.unwrap_or_default()).is_ok_and(|named| named == first)
    });
    let mut bytes = ini_writer::remove_ini_keys(bytes, "VERA", &[OLD_SWITCH]);
    if !same {
        bytes = set_ini_values(&bytes, "Paths", &[("Mod", first)]);
    }
    if folders.len() < 2 {
        return ini_writer::remove_ini_sections(&bytes, |section| {
            section.eq_ignore_ascii_case("MultiMod")
        });
    }
    let indices: Vec<String> = (0..folders.len()).map(|index| index.to_string()).collect();
    let mut list = vec![(FOLLOWS_MOD, "yes")];
    list.extend(indices.iter().map(String::as_str).zip(folders.iter().map(String::as_str)));
    ini_writer::replace_ini_section(&bytes, "MultiMod", &list)
}

/// The sections of the player's mixes: `[ModMix1]` and so on, in the order
/// they were made.
const MIX_SECTION: &str = "ModMix";

/// Which mix `section` holds, if one. `[ModMix01]` is not `[ModMix1]`.
fn mix_number(section: &str) -> Option<u32> {
    let (name, digits) = section.split_at_checked(MIX_SECTION.len())?;
    let number = digits.parse::<u32>().ok()?;
    (name.eq_ignore_ascii_case(MIX_SECTION) && number.to_string() == digits).then_some(number)
}

/// The player's mixes in `bytes`, oldest first.
pub fn read_mod_mixes(bytes: &[u8]) -> Vec<ModMix> {
    let settings = StartupIni::new(bytes);
    let order = settings.mod_order().unwrap_or_default();
    settings.mod_mixes(&order)
}

/// The mods `bytes` asks the next start to play, in load order; none is the
/// original game.
pub fn read_mod_order(bytes: &[u8]) -> Vec<String> {
    StartupIni::new(bytes).mod_order().unwrap_or_default()
}

/// `bytes` with `change` made to the player's mixes, and with the mix that only
/// `[MultiMod]` names as one of them. Which one is played is not said here
/// ([`write_mod_order`]). Every other mix stays as it was written, also one
/// that cannot be read.
pub fn change_mod_mixes(bytes: &[u8], change: Option<&MixChange>) -> std::io::Result<Vec<u8>> {
    let mut bytes = bytes.to_vec();
    let saved = StartupIni::new(&bytes).saved_mixes();
    let unsaved = read_mod_mixes(&bytes)
        .into_iter()
        .filter(|mix| !saved.iter().any(|(_, other)| other.plays(&mix.folders)));
    for mix in unsaved.collect::<Vec<_>>() {
        bytes = add_mix(&bytes, &mix)?;
    }
    let saved = StartupIni::new(&bytes).saved_mixes();
    let section = |number: u32| format!("{MIX_SECTION}{number}");
    let without = |bytes: &[u8], gone: u32| {
        ini_writer::remove_ini_sections(bytes, |section| mix_number(section) == Some(gone))
    };
    match change {
        None => {}
        Some(MixChange::Keep(mix)) => {
            match saved.iter().find(|(_, other)| other.plays(&mix.folders)) {
                Some((number, _)) => {
                    let name = ini_value(&mix.name)?;
                    bytes = set_ini_values(&bytes, &section(*number), &[("Name", &name)]);
                }
                None => bytes = add_mix(&bytes, mix)?,
            }
        }
        Some(MixChange::Edit { from, to }) => {
            let source = saved
                .iter()
                .find(|(_, mix)| mix.plays(from))
                .map(|(number, _)| *number);
            let target = saved
                .iter()
                .find(|(_, mix)| mix.plays(&to.folders))
                .map(|(number, _)| *number);
            match (source, target) {
                (Some(source), Some(target)) if source != target => {
                    let name = ini_value(&to.name)?;
                    bytes = set_ini_values(&bytes, &section(target), &[("Name", &name)]);
                    bytes = without(&bytes, source);
                }
                // Rebuild this section at the same number so a shorter mix
                // cannot inherit trailing entries from its previous order.
                (Some(source), _) => bytes = write_mix(&without(&bytes, source), source, to)?,
                (None, Some(target)) => {
                    let name = ini_value(&to.name)?;
                    bytes = set_ini_values(&bytes, &section(target), &[("Name", &name)]);
                }
                (None, None) => bytes = add_mix(&bytes, to)?,
            }
        }
        Some(MixChange::Drop(folders)) => {
            for (number, _) in saved.iter().filter(|(_, mix)| mix.plays(folders)) {
                bytes = without(&bytes, *number);
            }
        }
        Some(MixChange::Replace { folder, to }) => {
            let holds = |mix: &ModMix| mix.folders.iter().any(|f| f.eq_ignore_ascii_case(folder));
            let (changed, mut others): (Vec<_>, Vec<_>) =
                saved.into_iter().partition(|(_, mix)| holds(mix));
            for (number, mut mix) in changed {
                mix.folders = replace_folder(&mix.folders, folder, to.as_deref());
                bytes = without(&bytes, number);
                // One mod is no mix, and two mixes are not the same.
                if mix.folders.len() > 1 && !others.iter().any(|(_, other)| other.plays(&mix.folders)) {
                    bytes = write_mix(&bytes, number, &mix)?;
                    others.push((number, mix));
                }
            }
        }
    }
    Ok(bytes)
}

/// `order` with `to` in the place of `folder`, or without it.
pub fn replace_folder(order: &[String], folder: &str, to: Option<&str>) -> Vec<String> {
    let changed = order.iter().filter_map(|kept| {
        if kept.eq_ignore_ascii_case(folder) { to.map(str::to_owned) } else { Some(kept.clone()) }
    });
    changed.collect()
}

/// `bytes` with `mix` after the mixes there are, whether they can be read or not.
fn add_mix(bytes: &[u8], mix: &ModMix) -> std::io::Result<Vec<u8>> {
    let settings = StartupIni::new(bytes);
    let taken = settings.entries.iter().filter_map(|(section, _, _)| mix_number(section));
    write_mix(bytes, taken.max().unwrap_or(0).saturating_add(1), mix)
}

fn write_mix(bytes: &[u8], number: u32, mix: &ModMix) -> std::io::Result<Vec<u8>> {
    let mut values = vec![("Name".to_owned(), ini_value(&mix.name)?)];
    for (index, folder) in mix.folders.iter().enumerate() {
        values.push((index.to_string(), ini_value(folder)?));
    }
    let values: Vec<_> = values.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
    Ok(set_ini_values(bytes, &format!("{MIX_SECTION}{number}"), &values))
}

/// `bytes` with a mix from the experimental option kept as mixes are kept now.
/// Every save of the settings does this first: the same save may change
/// `ExperimentalMaster`, which decided whether that mix was played.
pub fn settle_mod_order(bytes: &[u8]) -> Vec<u8> {
    let settings = StartupIni::new(bytes);
    if matches!(settings.get("VERA", OLD_SWITCH), Ok(None)) {
        return bytes.to_vec();
    }
    let order = settings.mod_order().and_then(|order| {
        let values = order.iter().map(|folder| ini_value(folder));
        Ok(values.collect::<std::io::Result<Vec<_>>>()?)
    });
    // The mix first: with one mod to play, the order no longer lists it.
    let settled = order.and_then(|order| Ok(write_mod_order(&change_mod_mixes(bytes, None)?, &order)));
    match settled {
        Ok(settled) => settled,
        Err(error) => {
            log::warn!("VERA.INI: the saved mods stay as they are: {error:#}");
            bytes.to_vec()
        }
    }
}

pub(super) struct StartupIni<'a> {
    entries: Vec<(&'a str, &'a str, &'a [u8])>,
}

impl<'a> StartupIni<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        let mut section = "";
        let mut entries = Vec::new();
        for line in bytes
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(bytes)
            .split(|b| *b == b'\n')
        {
            let line = line.trim_ascii();
            match line.first() {
                Some(b'[') => {
                    section =
                        crate::util::ini_writer::section_header_name(line).unwrap_or_default();
                }
                None | Some(b';' | b'#') => (),
                _ => {
                    let mut fields = line.splitn(2, |b| *b == b'=');
                    if let (Some(key), Some(value)) = (fields.next(), fields.next())
                        && let Ok(key) = std::str::from_utf8(key)
                    {
                        entries.push((section, key.trim(), value.trim_ascii()));
                    }
                }
            }
        }
        Self { entries }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(super) fn ignore_paths(&mut self) {
        self.entries
            .retain(|(section, _, _)| !section.eq_ignore_ascii_case("Paths"));
    }

    fn decode_value(&self, section: &str, key: &str, raw: &'a [u8]) -> Result<&'a str> {
        let raw = if let Some(quoted) = raw.strip_prefix(b"\"") {
            quoted
                .rsplitn(2, |b| *b == b'"')
                .nth(1)
                .with_context(|| format!("[{section}] {key}: unterminated quote"))?
        } else {
            raw.split(|b| *b == b';')
                .next()
                .unwrap_or_default()
                .trim_ascii_end()
        };
        let value =
            std::str::from_utf8(raw).with_context(|| format!("[{section}] {key} must be UTF-8"))?;
        ensure!(!value.contains('\0'), "invalid [{section}] {key}");
        Ok(value)
    }

    pub(super) fn get(&self, section: &str, key: &str) -> Result<Option<&'a str>> {
        let Some((_, _, raw)) = self
            .entries
            .iter()
            .find(|(s, k, _)| s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key))
        else {
            return Ok(None);
        };
        self.decode_value(section, key, raw).map(Some)
    }

    /// The mods to play with, in load order. `[Paths] Mod` names the first and
    /// `[MultiMod]` lists two or more. The list counts only while it starts
    /// with that mod, so a `Mod=` that a player, a launcher or an older
    /// version has written since wins. Versions from when mixing mods was an
    /// experimental option kept the two apart. While their switches are on in
    /// the settings ([`settle_mod_order`] takes them out), the list wins as it
    /// did there, and an empty one (`0=`) is the original game. With them off,
    /// a list without `FollowsMod` is one they did not play.
    fn mod_order(&self) -> Result<Vec<String>> {
        let first = self.get("Paths", "Mod")?.filter(|name| !name.is_empty());
        // A value the Options page could not read was off there too.
        let ticked = |key| self.flag("VERA", key, false).unwrap_or(false);
        let listed = self.listed_mods("MultiMod");
        let has = |section, key| self.get(section, key).map_or(true, |value| value.is_some());
        let counts = |list: &[String]| {
            if ticked("ExperimentalMaster") && ticked(OLD_SWITCH) {
                return true;
            }
            if has("VERA", OLD_SWITCH) && !has("MultiMod", FOLLOWS_MOD) {
                return false;
            }
            first.is_some_and(|first| {
                list.first()
                    .is_some_and(|listed| listed.eq_ignore_ascii_case(first))
            })
        };
        Ok(match listed {
            Some(list) if counts(&list) => list,
            _ => first.map(str::to_owned).into_iter().collect(),
        })
    }

    /// The player's mixes, oldest first, and last the ones only `[MultiMod]`
    /// names: `order`, which VERA.INI asks for, and a mix that another program
    /// has since set aside by naming another mod in `[Paths] Mod`.
    fn mod_mixes(&self, order: &[String]) -> Vec<ModMix> {
        let follows = matches!(self.get("MultiMod", FOLLOWS_MOD), Ok(Some(_)));
        let set_aside = self.listed_mods("MultiMod").filter(|_| follows).unwrap_or_default();
        let unnamed = [order.to_vec(), set_aside].map(|folders| ModMix {
            name: String::new(),
            folders,
        });
        let saved = self.saved_mixes().into_iter().map(|(_, mix)| mix);
        let mut mixes = Vec::<ModMix>::new();
        for mix in saved.chain(unnamed) {
            if mix.folders.len() > 1 && !mixes.iter().any(|other| other.plays(&mix.folders)) {
                mixes.push(mix);
            }
        }
        mixes
    }

    /// The `[ModMix1]` sections that hold two mods or more, by their number.
    fn saved_mixes(&self) -> Vec<(u32, ModMix)> {
        let numbers: std::collections::BTreeMap<u32, &str> = self
            .entries
            .iter()
            .filter_map(|(section, _, _)| Some((mix_number(section)?, *section)))
            .collect();
        let mixes = numbers.into_iter().map(|(number, section)| {
            let name = self.get(section, "Name").ok().flatten().unwrap_or_default();
            let folders = self.listed_mods(section).unwrap_or_default();
            (number, ModMix { name: name.to_owned(), folders })
        });
        mixes.filter(|(_, mix)| mix.folders.len() > 1).collect()
    }

    /// The mods `list` names in order; `None` without the section.
    fn listed_mods(&self, list: &str) -> Option<Vec<String>> {
        let mut by_index = std::collections::BTreeMap::<usize, (&'a str, &'a [u8])>::new();
        for &(section, key, raw) in &self.entries {
            if !section.eq_ignore_ascii_case(list) {
                continue;
            }
            let Ok(index) = key.parse::<usize>() else {
                continue;
            };
            by_index.entry(index).or_insert((key, raw));
        }
        if by_index.is_empty() {
            return None;
        }
        let mut order = Vec::new();
        for (_, (key, raw)) in by_index {
            // A folder name that is not text names no mod, and must not stop
            // the game from starting.
            let Ok(value) = self.decode_value(list, key, raw) else {
                log::warn!("VERA.INI: [{list}] {key} is not readable text; skipped");
                continue;
            };
            if value.is_empty() {
                continue;
            }
            order.push(value.to_owned());
            if order.len() >= crate::util::multi_mod_manifest::MAX_MOD_LAYERS {
                break;
            }
        }
        Some(order)
    }

    pub(super) fn flag(&self, section: &str, key: &str, default: bool) -> Result<bool> {
        Ok(self.optional_flag(section, key)?.unwrap_or(default))
    }

    fn optional_flag(&self, section: &str, key: &str) -> Result<Option<bool>> {
        match self
            .get(section, key)?
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            None | Some("") => Ok(None),
            Some("yes" | "true" | "on" | "1") => Ok(Some(true)),
            Some("no" | "false" | "off" | "0") => Ok(Some(false)),
            _ => bail!("expected yes or no for [{section}] {key}"),
        }
    }

    pub(super) fn installation(&self, directory: &Path) -> Result<Option<PathBuf>> {
        Ok(self
            .get("Paths", "InstallDir")?
            .filter(|s| !s.is_empty())
            .map(|path| join_folder(directory, Path::new(path))))
    }

    pub(super) fn config(&self, directory: &Path, fallback: &Path) -> Result<GameConfig> {
        let game = self.get("Paths", "GameDir")?.filter(|s| !s.is_empty());
        let installation = self.installation(directory)?;
        let base = installation.as_deref().unwrap_or(directory);
        let ra2_dir = game.map_or_else(
            || fallback.to_owned(),
            |path| join_folder(base, Path::new(path)),
        );
        let root = |key| -> Result<_> {
            Ok(self
                .get("INI", key)?
                .filter(|s| !s.is_empty())
                .map(str::to_owned))
        };
        let ini = crate::util::ini_roots::IniRootConfig {
            profile: root("Profile")?
                .unwrap_or_else(|| "yr".into())
                .to_ascii_lowercase()
                .parse()
                .map_err(anyhow::Error::msg)?,
            rules: root("Rules")?,
            art: root("Art")?,
            ai: root("AI")?,
            sound: root("Sound")?,
            eva: root("EVA")?,
            theater_suffix: root("TheaterSuffix")?,
            theme: root("Theme")?,
            battle: root("Battle")?,
            mission: root("Mission")?,
            mapsel: root("MapSel")?,
            modes: root("Modes")?,
            map_catalog: root("MapCatalog")?,
        };
        ini.validate().map_err(anyhow::Error::msg)?;
        let replay = ReplayConfig::default();
        let mod_order = self.mod_order()?;
        Ok(GameConfig {
            ini,
            paths: PathsConfig {
                legacy_settings_dir: directory.to_owned(),
                settings_dir: directory.to_owned(),
                ra2_dir,
                saved_game_dir: game.is_some(),
                mod_name: self.get("Paths", "Mod")?.map(str::to_owned),
                mod_mixes: self.mod_mixes(&mod_order),
                mod_order,
                migration: None,
            },
            graphics: GraphicsConfig {
                extra_animations: self.flag("VERA", "ExtraAnimations", true)?,
                translucent_fog: self.flag("VERA", "TranslucentFog", false)?,
                fog_hides_objects: self.flag("VERA", "FogHidesObjects", false)?,
                radar_coverage: self.optional_flag("VERA", "RadarCoverage")?,
                unit_command_panel: self.optional_flag("VERA", "UnitCommandPanel")?,
                high_terrain_building_lift: self.flag("VERA", "HighTerrainBuildingLift", false)?,
            },
            gameplay: GameplayConfig {
                input_delay_ticks: self
                    .get("VERA", "InputDelayTicks")?
                    .map(str::parse)
                    .transpose()
                    .context("[VERA] InputDelayTicks must be a whole number")?
                    .unwrap_or_else(default_input_delay_ticks),
                pause_on_focus_loss: self.flag("VERA", "PauseOnFocusLoss", false)?,
            },
            profile: ProfileConfig {
                name: self.get("VERA", "PlayerName")?.map(str::to_owned),
            },
            replay: ReplayConfig {
                compress: self.flag("VERA", "CompressReplays", replay.compress)?,
                share: self.flag("VERA", "ShareReplays", replay.share)?,
                keep_segments: self
                    .get("VERA", "ReplayKeepSegments")?
                    .map(str::parse)
                    .transpose()
                    .context("[VERA] ReplayKeepSegments must be a whole number")?
                    .unwrap_or(replay.keep_segments),
                keep_plain_segments: self
                    .get("VERA", "ReplayKeepPlain")?
                    .map(str::parse)
                    .transpose()
                    .context("[VERA] ReplayKeepPlain must be a whole number")?
                    .unwrap_or(replay.keep_plain_segments),
            }
            .normalized(),
        })
    }
}

/// A first-run folder picker or installer may have written the path before
/// the first import of the player's options and keyboard.
pub fn needs_import(bytes: &[u8]) -> bool {
    StartupIni::new(bytes)
        .flag("Paths", "ImportSettings", false)
        .unwrap_or(false)
}

pub(super) fn new_profile() -> Vec<u8> {
    b"[Paths]\r\nImportSettings=yes\r\n".to_vec()
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn publish_profile(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    fs::write_regular_atomic(path, bytes)
}

impl PathsConfig {
    /// Bytes an options editor will see after a pending upgrade, without
    /// writing the profile during inspection or an abandoned edit.
    pub fn preview_migration(&self, previous: Option<Vec<u8>>) -> std::io::Result<Option<Vec<u8>>> {
        match &self.migration {
            Some(migration) => migration
                .merge(previous)
                .map(Some)
                .map_err(std::io::Error::other),
            None => Ok(previous),
        }
    }

    /// Probes and asset readers see migrated values without changing any files.
    /// Only a writable game launch or an explicit installation commits them.
    pub fn commit_migration(&self) -> std::io::Result<()> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(migration) = &self.migration {
            migration.commit(self.settings_dir(), &self.ra2_dir)?;
        }
        Ok(())
    }
}

/// Edit the selected profile without re-encoding unrelated sections.
pub fn profile_for_game(directory: &Path, game: &Path) -> Result<Vec<u8>> {
    ensure!(
        !resolved_directory(directory).starts_with(resolved_directory(game)),
        "VERA settings must be outside the game folder"
    );
    let path = profile_path(directory);
    let bytes = read_optional(&path)?.unwrap_or_else(new_profile);
    let ini = StartupIni::new(&bytes);
    if let Some(saved) = ini.get("Paths", "GameDir")?.filter(|s| !s.is_empty()) {
        let root = ini.installation(directory)?;
        let current = join_folder(root.as_deref().unwrap_or(directory), Path::new(saved));
        if resolved_directory(&current) == resolved_directory(game) {
            // A repair install selecting the same game must not pin a
            // portable, relative path to today's drive letter.
            return Ok(bytes);
        }
    }
    let value = ini_value(game.to_str().context("game folder is not UTF-8")?)?;
    Ok(set_ini_values(&bytes, "Paths", &[("GameDir", &value)]))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn select_game_folder(directory: &Path, game: &Path) -> Result<()> {
    ensure!(
        !resolved_directory(directory).starts_with(resolved_directory(game)),
        "VERA settings must be outside the game folder"
    );
    // Resolve a locator before checking the destination. A read-only asset
    // fallback must never redirect an explicit write into a different profile.
    let config =
        GameConfig::read_explicit(directory, game, default_settings_dir().ok().as_deref())?;
    ensure!(
        !resolved_directory(config.paths.settings_dir()).starts_with(resolved_directory(game)),
        "VERA settings must be outside the game folder"
    );
    config.paths.commit_migration()?;
    let directory = config.paths.settings_dir();
    let bytes = profile_for_game(directory, game)?;
    publish_profile(&profile_path(directory), &bytes)?;
    Ok(())
}
