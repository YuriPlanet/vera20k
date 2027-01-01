//! A mod's map additions: INI files that the game adds to the map of every
//! Skirmish and online match, such as an AI another author made.
//!
//! VERA-only. gamemd reads one map file; launchers merged such option files
//! into the map they handed the game. Here a player puts the file, as its
//! author ships it, in a folder of its own in `Mods` and picks that folder as
//! the mod (docs/en/modding.md). The folder counts only while it holds nothing
//! else the game reads: besides INI files the game has no use for, only notes
//! and pictures ([`NOTES`]), subfolders, VERA's own files
//! ([`mod_files::uncompared`]) and what systems leave there
//! ([`mods::left_by_a_system`]). A mod with any other file, such as its own
//! `rulesmd.ini` or an archive, adds nothing to maps.
//!
//! [`reach`] says which matches play them. `ProcessAssets::map_additions`
//! reads them once a start, so the matches play what the network rules
//! agreement compares, and the loader merges them into the map
//! (`MapLoadInitial::with_mod_additions`).
//!
//! [`mod_files::uncompared`]: crate::app::mod_files::uncompared
//! [`mods::left_by_a_system`]: crate::app::mods::left_by_a_system

use std::path::Path;

use crate::rules::ini_parser::IniFile;
use crate::util::file_system;

/// The most of one addition that is read: an AI's file holds a few hundred
/// KB.
const FILE_LIMIT: u64 = 8 * 1024 * 1024;

/// INI files that the game reads, or that a folder holds only as a mod of its
/// own, by name without case. Every name ending in `md.ini` counts too
/// ([`is_addition`]): Yuri's Revenge's own files, such as `rulesmd.ini`, its
/// mode and theater INIs, and a campaign mission's, such as `all04dmd.ini`
/// (`select_campaign_named_ini_for_full_init`). Here are the rest: the files
/// beside them, the files a launcher writes for a match, VERA's settings,
/// and Red Alert 2's own. The selected mod's declared root and catalog names
/// are supplied by the process asset owner rather than listed here.
const GAME_INIS: [&str; 17] = [
    "langrule.ini",
    "tmcj4f.ini",
    "spawn.ini",
    "spawnmap.ini",
    "vera.ini",
    "verarules.ini",
    "rules.ini",
    "art.ini",
    "ai.ini",
    "sound.ini",
    "eva.ini",
    "theme.ini",
    "battle.ini",
    "rmg.ini",
    "temperat.ini",
    "snow.ini",
    "urban.ini",
];

/// Extensions of notes and pictures, which the game never reads, so a folder
/// may hold them beside its additions, as it may a file without an extension,
/// such as a `LICENSE`.
const NOTES: [&str; 10] = [
    "txt", "md", "pdf", "png", "jpg", "jpeg", "gif", "url", "htm", "html",
];

/// A match plays a mod's map additions unless it is a campaign mission, a
/// cooperative one too, or on a random map, which reads its rules while it is
/// made.
pub fn reach(mod_map_additions: bool, physical_map_file: &str) -> bool {
    mod_map_additions && !crate::map::rmg::is_seed_selection(physical_map_file)
}

/// What a mod's folder adds to each map, in the order the game lists the
/// folder: a later file's keys win over an earlier one's.
#[derive(Debug)]
pub struct MapAdditions {
    names: Vec<String>,
    files: Vec<IniFile>,
}

impl MapAdditions {
    /// Paste the selected client mode's code and any default-enabled
    /// `GameOptions.ini` map-code files into the authored map through the
    /// same merge as other additions. The client may also ask for map
    /// object replacement or another mode-dependent INI. Those are not a
    /// plain INI merge and must not be silently ignored.
    pub fn client_mode(
        assets: &crate::assets::asset_manager::AssetManager,
        map: &str,
        mode: &crate::skirmish_launch::SkirmishLaunchMode,
        super_weapons: bool,
    ) -> Result<Option<Self>, String> {
        let Some(client) = assets.client_install() else {
            return Ok(None);
        };
        // Launchers may pass a relative catalog key or an absolute map path.
        // Normalize separators before resolving paths, including on Unix.
        let normalized = map.replace('\\', "/");
        let relative = assets.mod_dir().and_then(|root| {
            let root = file_system::canonicalize(root).ok()?;
            let candidate = if Path::new(map).is_absolute() {
                Path::new(map)
            } else {
                Path::new(&normalized)
            };
            let path = file_system::canonicalize(root.join(candidate))
                .or_else(|_| file_system::canonicalize(candidate))
                .ok()?;
            let name = path.strip_prefix(&root).ok()?;
            Some(name.to_string_lossy().replace('\\', "/"))
        });
        let normalized_map = relative.as_deref().unwrap_or(&normalized);
        let Some(map) = client
            .maps
            .iter()
            .find(|entry| entry.file_name.eq_ignore_ascii_case(normalized_map))
        else {
            return Ok(None);
        };
        Self::for_catalog_entry(assets, client, map, mode, super_weapons)
    }

    /// An absolute launch path becomes a bare filename in the journal and the
    /// embedded copy lives outside the catalog. Only use a matching name's
    /// additions when they reproduce the recorded INI. In particular, leave
    /// an unrelated map with the same name alone.
    pub fn replay_client_mode(
        assets: &crate::assets::asset_manager::AssetManager,
        name: &str,
        mode: &crate::skirmish_launch::SkirmishLaunchMode,
        super_weapons: bool,
        original: &IniFile,
        later: Option<&Self>,
        expected: u64,
    ) -> Option<Self> {
        let client = assets.client_install()?;
        // Match the loader's order. A mod can add its own INIs after
        // the client options, including on an unrelated external map.
        let matches = |code: Option<&Self>| {
            if code.is_none() && later.is_none() {
                return original.content_hash() == expected;
            }
            let mut merged = original.clone();
            for layer in code.into_iter().chain(later) {
                for file in layer.files() {
                    merged.merge_source_sections(file, true);
                }
                merged.remove_digest_for_checked_load();
            }
            merged.content_hash() == expected
        };
        if matches(None) {
            return None;
        }
        // A relative catalog path survives in the journal. Preserve its
        // directory and try the legacy digest for it too.
        let name = name.replace('\\', "/");
        let qualified = name.contains('/');
        let lookup = |mode: &crate::skirmish_launch::SkirmishLaunchMode, super_weapons: bool| {
            client
                .maps
                .iter()
                .filter(|entry| {
                    if qualified {
                        entry.file_name.eq_ignore_ascii_case(&name)
                    } else {
                        entry.file_name.rsplit('/').next()
                            .is_some_and(|leaf| leaf.eq_ignore_ascii_case(&name))
                    }
                })
                .find_map(|entry| {
                    let code =
                        Self::for_catalog_entry(assets, client, entry, mode, super_weapons).ok()??;
                    matches(Some(&code)).then_some(code)
                })
        };
        // Older recordings can predate the Superweapons dropdown, the
        // dedicated Free For All code, or both. Require an exact map digest.
        let recover = |mode: &crate::skirmish_launch::SkirmishLaunchMode| {
            lookup(mode, super_weapons)
                .or_else(|| (!super_weapons).then(|| lookup(mode, true)).flatten())
        };
        recover(mode).or_else(|| {
            if mode.class != crate::skirmish_modes::MpModeClass::FreeForAll
                || !mode.map_filter.is_empty()
                || !mode.allies_allowed
            {
                return None;
            }
            // Only the redirected roster entry can have a pre-change
            // Standard recording. Don't bypass the normal identity check.
            let roster = crate::skirmish_modes::skirmish_modes_from_assets(assets).ok()?;
            if !roster.iter().any(|row| {
                row.class == mode.class
                    && row.id == mode.id
                    && row.override_file.eq_ignore_ascii_case(&mode.override_file)
                    && row.client_teams.force_no_teams
                    && row.map_filter.eq_ignore_ascii_case("Free for All")
            }) {
                return None;
            }
            let mut legacy = mode.clone();
            legacy.map_filter = "standard".into();
            recover(&legacy)
        })
    }

    fn for_catalog_entry(
        assets: &crate::assets::asset_manager::AssetManager,
        client: &crate::assets::client_install::ClientInstall,
        map: &crate::assets::client_install::ClientMap,
        mode: &crate::skirmish_launch::SkirmishLaunchMode,
        super_weapons: bool,
    ) -> Result<Option<Self>, String> {
        let supports_mode = |mode_name: &str| {
            map.game_modes
                .iter()
                .any(|name| name.eq_ignore_ascii_case(mode_name))
        };
        // Blueprints retain the native mode identity, not its menu filter.
        // Resolve its filter from the same roster to reproduce the map bytes.
        let roster;
        let mode_name = if mode.map_filter.is_empty() {
            roster = crate::skirmish_modes::skirmish_modes_from_assets(assets)
                .map_err(|error| error.to_string())?;
            let mut matching = roster.iter().filter(|row| {
                row.id == mode.id
                    && row.class == mode.class
                    && row.override_file.eq_ignore_ascii_case(&mode.override_file)
                    && supports_mode(&row.map_filter)
            });
            let recorded = matching
                .next()
                .ok_or_else(|| format!("This mod does not have recorded mode {}.", mode.id))?;
            if matching.any(|row| !row.map_filter.eq_ignore_ascii_case(&recorded.map_filter)) {
                return Err(format!(
                    "This replay does not identify which mode {} to use.",
                    mode.id
                ));
            }
            recorded.map_filter.as_str()
        } else {
            mode.map_filter.as_str()
        };
        if !supports_mode(mode_name) {
            return Err(format!(
                "This map does not support the {mode_name} mode. Choose another map or mode."
            ));
        }
        let mut paths = Vec::new();
        let entry = client
            .modes
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(mode_name));
        if let Some(path) = entry.and_then(|entry| entry.map_code.as_deref()) {
            paths.push(path);
        }
        let options = entry
            .and_then(|entry| entry.option_code.as_ref())
            .unwrap_or(&client.default_option_code);
        for option_path in options {
            let option_path = option_path.as_path();
            if !paths.contains(&option_path) {
                paths.push(option_path);
            }
        }
        if !super_weapons
            && let Some(option_path) = client.superweapon_disabled_code.as_deref()
            && !paths.contains(&option_path)
        {
            paths.push(option_path);
        }
        if paths.is_empty() {
            return Ok(None);
        }
        let mut names = Vec::with_capacity(paths.len());
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let file = read_file(path).map_err(|error| {
                format!("Could not read map code from {}: {error}", path.display())
            })?;
            if [
                "GameModeIncludes",
                "ReplaceMapAircraft",
                "ReplaceMapInfantry",
                "ReplaceMapUnits",
                "ReplaceMapStructures",
                "ReplaceMapTerrain",
            ]
            .iter()
            .any(|section| file.section(section).is_some())
            {
                return Err(format!(
                    "The {mode_name} mode uses map code this build cannot apply. Choose another mode."
                ));
            }
            names.push(path.display().to_string());
            files.push(file);
        }
        Ok(Some(Self { names, files }))
    }

    /// The additions of the mod in `dir`; `None` when the folder holds none,
    /// holds another file the game reads (see the module), or cannot be
    /// listed. `roots` are the INI files this game reads under names
    /// `VERA.INI` can pick: the Rules, Art, AI, sound and theater files. An
    /// addition that cannot be read is the error, which a player is shown.
    pub fn read(dir: &Path, roots: &[String]) -> Result<Option<Self>, String> {
        let listing = match crate::util::case_insensitive_path::native_listing(dir) {
            Ok(listing) => listing,
            Err(error) => {
                log::warn!("Could not list the mod in {}: {error}", dir.display());
                return Ok(None);
            }
        };
        let mut found = Vec::new();
        let mut game_file = None;
        for path in listing {
            let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };
            // As the pre-match check compares a mod's files: only what can
            // be read as a file counts.
            if !file_system::metadata(&path).is_ok_and(|entry| entry.is_file())
                || crate::app::mods::left_by_a_system(&name)
                || crate::app::mod_files::uncompared(&name)
                || is_note(&name)
            {
                continue;
            }
            if is_addition(&name, roots) {
                found.push((name.into_owned(), path));
            } else {
                game_file.get_or_insert(name.into_owned());
            }
        }
        if let Some(game_file) = game_file {
            if !found.is_empty() {
                log::info!("The mod holds {game_file}, so it adds no INI files to maps");
            }
            return Ok(None);
        }
        if found.is_empty() {
            return Ok(None);
        }
        let mut additions = Self {
            names: Vec::with_capacity(found.len()),
            files: Vec::with_capacity(found.len()),
        };
        for (name, path) in found {
            let file = read_file(&path).map_err(|error| {
                format!(
                    "The mod's {name} could not be read: {error}. Fix the file, or pick \
                     another mod under Options, Mods."
                )
            })?;
            additions.names.push(name);
            additions.files.push(file);
        }
        Ok(Some(additions))
    }

    /// Read explicit addition INI files listed in `relative_files` in exact
    /// order (used when combining pure map-addition mods
    /// with a full mod).
    pub fn read_explicit(dir: &Path, relative_files: &[String]) -> Result<Option<Self>, String> {
        if relative_files.is_empty() {
            return Ok(None);
        }
        let mut additions = Self {
            names: Vec::with_capacity(relative_files.len()),
            files: Vec::with_capacity(relative_files.len()),
        };
        for rel in relative_files {
            let path = dir.join(rel);
            let file = read_file(&path).map_err(|error| {
                format!(
                    "The mod's {rel} could not be read: {error}. Fix the file, or pick \
                     another mod under Options, Mods."
                )
            })?;
            additions.names.push(rel.clone());
            additions.files.push(file);
        }
        Ok(Some(additions))
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn files(&self) -> &[IniFile] {
        &self.files
    }

    /// What the additions hold, in their order, as one digest for the network
    /// rules agreement (`ProcessAssets::multiplayer_rules_digest`).
    pub fn digest(&self) -> String {
        let mut bytes = b"VERA20k map additions v1\0".to_vec();
        for file in &self.files {
            bytes.extend_from_slice(file.multiplayer_digest().as_bytes());
        }
        crate::util::sha256::sha256_hex(&bytes)
    }
}

/// Whether `dir` is a pure map-addition mod folder (contains at least one
/// addition INI and no game-readable files outside notes/metadata).
pub fn is_pure_addition_mod(dir: &Path, roots: &[String]) -> bool {
    if crate::assets::mod_definition::ModDefinition::read(dir)
        .is_ok_and(|def| def.net_transport.is_some())
    {
        return false;
    }
    let Ok(listing) = crate::util::case_insensitive_path::native_listing(dir) else {
        return false;
    };
    let mut saw_addition = false;
    for path in listing {
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
            continue;
        };
        if !file_system::metadata(&path).is_ok_and(|entry| entry.is_file())
            || crate::app::mods::left_by_a_system(&name)
            || crate::app::mod_files::uncompared(&name)
            || is_note(&name)
        {
            continue;
        }
        if is_addition(&name, roots) {
            saw_addition = true;
        } else {
            return false;
        }
    }
    saw_addition
}

fn is_note(name: &str) -> bool {
    Path::new(name).extension().is_none_or(|extension| {
        NOTES
            .iter()
            .any(|note| extension.eq_ignore_ascii_case(note))
    })
}

/// An INI file that the game has no use for ([`GAME_INIS`]).
fn is_addition(name: &str, roots: &[String]) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".ini")
        && !lower.ends_with("md.ini")
        && !GAME_INIS.contains(&lower.as_str())
        && !roots.iter().any(|root| root.eq_ignore_ascii_case(name))
}

fn read_file(path: &Path) -> Result<IniFile, String> {
    let mut bytes = crate::util::content_crypt::read_bounded(path, FILE_LIMIT).map_err(|error| {
        if error.kind() == std::io::ErrorKind::FileTooLarge {
            format!("it is larger than {} MB", FILE_LIMIT >> 20)
        } else {
            error.to_string()
        }
    })?;
    // The INI reader drops a last line that has no line end, as gamemd's
    // does; a launcher wrote the merged map with one.
    if bytes.last().is_some_and(|last| *last != b'\n') {
        bytes.push(b'\n');
    }
    IniFile::from_bytes(&bytes).map_err(|error| error.to_string())
}

#[cfg(all(
    test,
    tests_app_leaf,
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::map::source::test_support::TestDirectory;
    use crate::util::ares_launch::AresSetting;
    use crate::util::ini_roots::IniRootConfig;

    #[test]
    fn an_extracted_client_folder_supplies_skirmish_maps_and_mode_code() {
        let install = audio_test_install("asset-client-catalog");
        let mod_dir = TestDirectory::new("extracted-client");
        for dir in [
            "Resources",
            "INI/Map Code",
            "INI/Game Options",
            "Maps/Standard",
        ] {
            std::fs::create_dir_all(mod_dir.path().join(dir)).unwrap();
        }
        for (file, data) in [
            (
                "Resources/ClientDefinitions.ini",
                "[Settings]\nMPMapsPath=INI\\maps.ini\n",
            ),
            (
                "Resources/GameOptions.ini",
                "[SkirmishLobby]\nCheckBoxes=chkStolenTech\n\
                 [chkStolenTech]\nChecked=True\nCustomIniPath=INI\\Game Options\\Stolen Tech.ini\n",
            ),
            (
                "INI/Game Options/Stolen Tech.ini",
                "[GACNST]\nSpyable=yes\n",
            ),
            (
                "INI/maps.ini",
                "[GameModes]\n0=Standard\n1=ClientOnly\n[Standard]\nCustomIniPath=INI\\Standard.ini\n\
                 [MultiMaps]\n0=Maps\\Standard\\other\n1=Maps\\Standard\\delta\n\
                 [Maps\\Standard\\other]\nGameModes=ClientOnly\n\
                 [Maps\\Standard\\delta]\nDescription=(2) River Delta\nGameModes=Standard\nMaxPlayers=2\n",
            ),
            ("INI/Map Code/Standard.ini", "[General]\nTeamRetaliate=no\n"),
            (
                "Maps/Standard/delta.map",
                "[Map]\nSize=0,0,25,25\nLocalSize=1,4,23,18\nTheater=TEMPERATE\n\
                 [Waypoints]\n0=10005\n1=20015\n2=15007\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
            ),
            ("Maps/Standard/other.map", "[Waypoints]\n0=10005\n1=20015\n"),
            (
                "MPModesMD.ini",
                "[Battle]\n1=GUI:Battle,STT:ModeBattle,MPBattleMD.ini,standard,true\n\
                 [FreeForAll]\n2=GUI:FreeForAll,STT:ModeFreeForAll,MPFreeForAllMD.ini,freeforall,true\n",
            ),
            ("Ares.dll", ""),
            ("Ares.dll.inj", ""),
        ] {
            mod_dir.write(file, data.as_bytes());
        }
        let mut assets = crate::asset_tools::root::open_mod_manager(
            install.path(),
            mod_dir.path(),
            false,
            Some(&IniRootConfig::default()),
            AresSetting::Auto,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        let records = crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
            install.path(),
            &mut assets,
            None,
        )
        .unwrap();

        assert_eq!(assets.ares_setting(), AresSetting::On);
        assert_eq!(modes.len(), 1);
        let [map] = records.as_slice() else {
            panic!("expected the single catalog map, got {}", records.len());
        };
        assert_eq!(map.file_name, "Maps/Standard/delta.map");
        assert_eq!(map.display_name, "(2) River Delta");
        assert_eq!(map.player_capacity, 2);
        assert!(crate::map::skirmish_scenarios::record_matches_mode(
            map, &modes[0]
        ));
        let mut mode = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(&modes[0]);
        mode.map_filter.clear(); // A replay blueprint only carries the native mode identity.
        let code = MapAdditions::client_mode(&assets, &map.file_name, &mode, true)
            .unwrap()
            .unwrap();
        assert!(
            !code.files()[0]
                .section_or_empty("General")
                .read_bool("TeamRetaliate", true)
        );
        assert!(
            code.files()[1]
                .section_or_empty("GACNST")
                .read_bool("Spyable", false)
        );
        let abs_map = mod_dir.path().join(&map.file_name);
        let absolute = abs_map.to_str().unwrap();
        for path in [absolute, &absolute.replace('/', "\\"), r"Maps\Standard\delta.map"] {
            let code = MapAdditions::client_mode(&assets, path, &mode, true).unwrap().unwrap();
            assert_eq!(code.files().len(), 2);
            assert!(code.files()[1].section_or_empty("GACNST").read_bool("Spyable", false));
        }
        let external = install.path().join("delta.map");
        std::fs::write(&external, "[Map]\n").unwrap();
        assert!(MapAdditions::client_mode(&assets, external.to_str().unwrap(), &mode, true).unwrap().is_none());
        // A packed replay of the absolute launch has just the basename and
        // the original bytes. Its parsed hash distinguishes an external map.
        let bytes = std::fs::read(&abs_map).unwrap();
        let original = crate::map::map_file::MapFile::from_bytes(&bytes).unwrap();
        let expected = crate::map::map_file::MapFile::from_bytes(&bytes)
            .unwrap()
            .with_additions(code.files())
            .unwrap()
            .ini
            .content_hash();
        let recover = |name, hash| {
            MapAdditions::replay_client_mode(&assets, name, &mode, true, &original.ini, None, hash)
        };
        let restored = recover("DELTA.map", expected).unwrap();
        assert_eq!(restored.digest(), code.digest());
        assert!(recover("delta.map", original.ini.content_hash()).is_none());
        assert!(recover("delta.map", expected ^ 1).is_none());
        assert!(recover("other.map", expected).is_none());
        let extra = MapAdditions {
            names: vec!["Additional.ini".into()],
            files: vec![IniFile::from_bytes(b"[General]\nTeamRetaliate=yes\n").unwrap()],
        };
        let combined = crate::map::map_file::MapFile::from_bytes(&bytes)
            .unwrap()
            .with_additions(code.files())
            .unwrap()
            .with_additions(extra.files())
            .unwrap();
        let recovered = MapAdditions::replay_client_mode(
            &assets,
            "delta.map",
            &mode,
            true,
            &original.ini,
            Some(&extra),
            combined.ini.content_hash(),
        );
        assert_eq!(recovered.unwrap().digest(), code.digest());
        mode.map_filter = "clientonly".to_string();
        assert!(MapAdditions::client_mode(&assets, &map.file_name, &mode, true).is_err());
    }

    #[test]
    fn client_superweapons_option_applies_its_disabling_map_code_only_when_off() {
        let install = audio_test_install("asset-client-superweapons");
        let mod_dir = TestDirectory::new("extracted-client-superweapons");
        for dir in [
            "Resources",
            "INI/Map Code",
            "INI/Game Options",
            "Maps/Standard",
        ] {
            std::fs::create_dir_all(mod_dir.path().join(dir)).unwrap();
        }
        for (file, data) in [
            (
                "Resources/ClientDefinitions.ini",
                "[Settings]\nMPMapsPath=INI\\maps.ini\n",
            ),
            (
                "Resources/GameOptions.ini",
                "[SkirmishLobby]\nDropDowns=cmbSuperweapons\n\
                 [cmbSuperweapons]\nOptionName=Superweapons\nDataWriteMode=MapCode\n\
                 DefaultIndex=0\nItems=INI\\Game Options\\Super All.ini,INI\\Game Options\\Super None.ini\n",
            ),
            (
                "INI/Game Options/Super All.ini",
                "[SuperBuilding]\nTechLevel=10\n",
            ),
            (
                "INI/Game Options/Super None.ini",
                "[SuperBuilding]\nTechLevel=11\n",
            ),
            (
                "INI/maps.ini",
                "[GameModes]\n0=Standard\n[Standard]\nCustomIniPath=INI\\Standard.ini\n\
                 [MultiMaps]\n0=Maps\\Standard\\delta\n\
                 [Maps\\Standard\\delta]\nDescription=(2) River Delta\nGameModes=Standard\nMaxPlayers=2\n",
            ),
            ("INI/Map Code/Standard.ini", "[General]\nTeamRetaliate=no\n"),
            (
                "Maps/Standard/delta.map",
                "[Map]\nSize=0,0,25,25\nLocalSize=1,4,23,18\nTheater=TEMPERATE\n\
                 [Waypoints]\n0=10005\n1=20015\n2=15007\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
            ),
            (
                "MPModesMD.ini",
                "[Battle]\n1=GUI:Battle,STT:ModeBattle,MPBattleMD.ini,standard,true\n",
            ),
            ("Ares.dll", ""),
            ("Ares.dll.inj", ""),
        ] {
            mod_dir.write(file, data.as_bytes());
        }
        let assets = crate::asset_tools::root::open_mod_manager(
            install.path(),
            mod_dir.path(),
            false,
            Some(&IniRootConfig::default()),
            AresSetting::Auto,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        let mode = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(&modes[0]);
        let map = "Maps/Standard/delta.map";

        let enabled = MapAdditions::client_mode(&assets, map, &mode, true)
            .unwrap()
            .unwrap();
        assert_eq!(enabled.files().len(), 2);
        assert_eq!(
            enabled.files()[1]
                .section_or_empty("SuperBuilding")
                .read_int("TechLevel", 0),
            10
        );

        let disabled = MapAdditions::client_mode(&assets, map, &mode, false)
            .unwrap()
            .unwrap();
        assert_eq!(disabled.files().len(), 3);
        assert_eq!(
            disabled.files()[2]
                .section_or_empty("SuperBuilding")
                .read_int("TechLevel", 0),
            11
        );

        let bytes = std::fs::read(mod_dir.path().join(map)).unwrap();
        let original = crate::map::map_file::MapFile::from_bytes(&bytes).unwrap();
        let expected = crate::map::map_file::MapFile::from_bytes(&bytes)
            .unwrap()
            .with_additions(disabled.files())
            .unwrap()
            .ini
            .content_hash();
        let restored = MapAdditions::replay_client_mode(
            &assets,
            "delta.map",
            &mode,
            false,
            &original.ini,
            None,
            expected,
        )
        .unwrap();
        assert_eq!(restored.digest(), disabled.digest());
        assert!(
            MapAdditions::replay_client_mode(
                &assets,
                "delta.map",
                &mode,
                true,
                &original.ini,
                None,
                expected
            )
            .is_none()
        );
        let expected_enabled = crate::map::map_file::MapFile::from_bytes(&bytes)
            .unwrap()
            .with_additions(enabled.files())
            .unwrap()
            .ini
            .content_hash();
        let recover = |name, hash| MapAdditions::replay_client_mode(
            &assets, name, &mode, false, &original.ini, None, hash,
        );
        for name in ["delta.map", map, r"maps\standard\delta.map"] {
            assert_eq!(recover(name, expected_enabled).unwrap().digest(), enabled.digest());
            assert_eq!(recover(name, expected).unwrap().digest(), disabled.digest());
        }
        assert!(recover("Maps/Other/delta.map", expected).is_none());
    }

    #[test]
    fn a_folder_of_unread_ini_files_adds_them_and_a_game_file_makes_it_a_mod() {
        let dir = TestDirectory::new("map-additions");
        // As its author ships it: the last line has no line end.
        dir.write("AI teams.ini", b"[Basic]\nIgnoreGlobalAITriggers=yes");
        dir.write("AI bases.INI", b"[General]\nAIMinorSuperReadyPercent=1\n");
        for other in [
            "README.md",
            "LICENSE",
            "mod.ini",
            "veraui.ini",
            "veraprofile.json",
            ".DS_Store",
            // The mod's text (`i18n::is_mod_strings_file`).
            "strings.ini",
            "strings.th.ini",
        ] {
            dir.write(other, b"[Mod]\nName=Hard\n");
        }
        std::fs::create_dir(dir.path().join("Screenshots")).unwrap();
        let roots = ["rulesx.ini".to_owned()];
        let additions = MapAdditions::read(dir.path(), &roots).unwrap().unwrap();
        assert_eq!(additions.names(), ["AI bases.INI", "AI teams.ini"]);
        let basic = additions.files()[1].section("Basic").unwrap();
        assert_eq!(basic.get_for_test("IgnoreGlobalAITriggers"), Some("yes"));
        // An archive, a campaign mission's INI, and a Rules file under the
        // name VERA.INI picked.
        for game_file in ["expandmd99.mix", "ALL04DMD.INI", "RulesX.ini"] {
            dir.write(game_file, b"[General]\n");
            let read = MapAdditions::read(dir.path(), &roots).unwrap();
            assert!(read.is_none(), "{game_file}");
            std::fs::remove_file(dir.path().join(game_file)).unwrap();
        }
    }

    #[test]
    fn client_free_for_all_does_not_inherit_battle_teams_or_alliance_code() {
        let install = audio_test_install("client-teams");
        let dir = TestDirectory::new("client-teams");
        for name in ["Resources", "INI/Map Code", "Maps"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        for (name, text) in [
            (
                "Resources/ClientDefinitions.ini",
                "[Settings]\nMPMapsPath=INI\\Maps.ini\n",
            ),
            (
                "Resources/GameOptions.ini",
                "[SkirmishLobby]\nCheckBoxes=Build,Diplomacy,Extra\n\
                 [Build]\nSpawnIniOption=BuildOffAlly\nChecked=yes\n\
                 [Diplomacy]\nSpawnIniOption=AlliesAllowed\nChecked=yes\nCustomIniPath=Ally.ini\n\
                 [Extra]\nChecked=yes\nCustomIniPath=Extra.ini\n",
            ),
            (
                "INI/Maps.ini",
                "[GameModes]\n0=Standard\n1=Free for All\n2=Unsupported\n\
                 [Free for All]\nForceNoTeams=true\nForcedOptions=Locks\nCustomIniPath=INI\\Free for All.ini\n\
                 [Locks]\nBuild=false\nDiplomacy=no\n\
                 [Unsupported]\nForceNoTeams=yes\nForcedOptions=Other\n[Other]\nExtra=false\n\
                 [MultiMaps]\n0=Maps\\Both\n1=Maps\\Battle\n\
                 [Maps\\Both]\nGameModes=Standard,Free for All,Unsupported\n\
                 [Maps\\Battle]\nGameModes=Standard,Free for All\nForceNoTeams=false\n",
            ),
            (
                "MPModesMD.ini",
                "[Battle]\n1=GUI:Battle,STT:Battle,Base.ini,standard,true\n\
                 [FreeForAll]\n2=GUI:FFA,STT:FFA,Absent.ini,standard,true\n\
                 3=GUI:Custom,STT:Custom,Present.ini,standard,true\n",
            ),
            (
                "Present.ini",
                "[MultiplayerDialogSettings]\nAlliesAllowed=yes\nMustAlly=yes\n",
            ),
            (
                "INI/Map Code/Free for All.ini",
                "[MultiplayerDialogSettings]\nAlliesAllowed=no\nAllyChangeAllowed=no\n",
            ),
            (
                "Ally.ini",
                "[MultiplayerDialogSettings]\nAlliesAllowed=yes\nAllyChangeAllowed=yes\n",
            ),
            ("Extra.ini", "[General]\nTeamRetaliate=no\n"),
            ("Maps/Both.map", "[Waypoints]\n0=10005\n1=20015\n"),
            ("Maps/Battle.map", "[Waypoints]\n0=10005\n1=20015\n"),
        ] {
            dir.write(name, text.as_bytes());
        }
        let assets = crate::asset_tools::root::open_mod_manager(
            install.path(),
            dir.path(),
            false,
            Some(&IniRootConfig::default()),
            AresSetting::Auto,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        let [battle, ffa, custom] = modes.as_slice() else {
            panic!("unexpected roster {modes:?}")
        };
        assert_eq!(battle.default_ai_team(), 3);
        assert!(custom.allies_allowed && custom.must_ally);
        assert_eq!(ffa.map_filter, "Free for All");
        assert!(!ffa.allies_allowed && !ffa.must_ally);
        assert!(ffa.client_teams.disable_build_off_ally && ffa.client_teams.disable_ingame_allying);
        assert_eq!(ffa.default_ai_team(), -2);
        assert_eq!(
            crate::assets::client_install::ClientInstall::unsupported_mode_names(dir.path())
                .unwrap(),
            ["Unsupported"]
        );
        let map = "Maps/Both.map";
        let launch = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode;
        let additions = |m| {
            MapAdditions::client_mode(&assets, map, &launch(m), true)
                .unwrap()
                .unwrap()
        };
        let ordinary = additions(battle);
        let solo = additions(ffa);
        assert!(MapAdditions::client_mode(&assets, "Maps/Battle.map", &launch(ffa), true).is_err());
        let original = IniFile::from_str("[Waypoints]\n0=10005\n1=20015\n");
        for (code, allied) in [(&ordinary, true), (&solo, false)] {
            let mut merged = original.clone();
            for file in code.files() {
                merged.merge_source_sections(file, true);
            }
            let settings = merged.section_or_empty("MultiplayerDialogSettings");
            assert_eq!(settings.read_bool("AlliesAllowed", !allied), allied);
            assert_eq!(settings.read_bool("AllyChangeAllowed", !allied), allied);
            assert!(
                !merged
                    .section_or_empty("General")
                    .read_bool("TeamRetaliate", true)
            );
            let mut recorded = launch(ffa);
            recorded.map_filter.clear();
            recorded.allies_allowed = allied;
            let recovered = MapAdditions::replay_client_mode(
                &assets,
                map,
                &recorded,
                true,
                &original,
                None,
                merged.content_hash(),
            )
            .unwrap();
            assert_eq!(recovered.digest(), code.digest());
            recorded.id = 99;
            assert!(
                MapAdditions::replay_client_mode(
                    &assets,
                    map,
                    &recorded,
                    true,
                    &original,
                    None,
                    merged.content_hash(),
                )
                .is_none()
            );
        }
    }
}
