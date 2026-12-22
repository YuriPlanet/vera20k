//! Saved random-map seeds: the `.SED` files the setup dialog's Load / Save /
//! Delete buttons browse.
//!
//! Metadata enumeration and persistence belong here; the browser owns selection,
//! descriptions and transactions. New filenames come from the shared CRT stream.

use std::path::{Path, PathBuf};

use super::options::RmgOptions;
use crate::util::file_system;
use crate::util::native_file_name::{self, NativeFileName};

/// The extension every saved seed carries. Matched case-insensitively — the
/// engine writes mixed case and players' files come from anywhere.
pub const SEED_EXTENSION: &str = "sed";

/// Names that live in the same directory with the same extension but are not
/// player-visible saves:
/// - the setup dialog's own working file, rewritten on every accept,
/// - the engine's last-played scratch copy,
/// - the network save, which is not a seed at all.
///
/// Listing any of these would offer the player a "save" that the engine
/// overwrites behind their back.
pub const RESERVED_SEED_NAMES: [&str; 3] = ["randmap.sed", "lastmap.sed", "savegame.net"];

/// Whether a file name is one of the reserved, non-browsable ones.
pub fn is_reserved_seed_name(file_name: &str) -> bool {
    let lowered = file_name.to_ascii_lowercase();
    RESERVED_SEED_NAMES.contains(&lowered.as_str())
}

/// Whether a file name is a browsable saved seed.
pub fn is_browsable_seed(file_name: &str) -> bool {
    Path::new(file_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(SEED_EXTENSION))
        && !is_reserved_seed_name(file_name)
}

/// A seed stays in the folder it came from when it is loaded, overwritten or
/// deleted. Older installations kept player saves beside the working seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeedFolder {
    RandomMaps,
    Legacy,
}

impl SeedFolder {
    fn path(self, maps: &Path) -> PathBuf {
        match self {
            Self::RandomMaps => maps.join("Random Maps"),
            Self::Legacy => maps.to_path_buf(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSeedFile {
    folder: SeedFolder,
    name: NativeFileName,
}

impl SavedSeedFile {
    /// New saves go in the Random Maps folder.
    pub fn in_random_maps(name: NativeFileName) -> Self {
        Self {
            folder: SeedFolder::RandomMaps,
            name,
        }
    }

    pub fn delete(&self, maps: &Path) -> std::io::Result<()> {
        native_file_name::delete(&self.folder.path(maps), &self.name)
    }
}

impl std::fmt::Display for SavedSeedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.name.fmt(f)
    }
}

/// Metadata accepted by MapSeed's callback, including invalid descriptions.
///
/// Native 0x00597D60 returns true for an empty description but marks it invalid.
/// RebuildEntryList 0x005596A0 sorts these records before omitting invalid rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSeed {
    pub file_name: SavedSeedFile,
    pub description: super::SeedDescription,
    /// Windows FILETIME ticks (100 ns since 1601), from the enumeration record.
    pub last_write_time: u64,
    pub dimensions: Option<[u16; 2]>,
    pub players: i32,
}

impl SavedSeed {
    pub fn is_valid(&self) -> bool {
        !self.description.is_empty()
    }
}

/// Enumerate accepted metadata in filesystem order. The browser adds its New
/// row before sorting the complete array; availability only tests valid data.
pub fn list_saved_seeds(maps: &Path) -> Vec<SavedSeed> {
    [SeedFolder::RandomMaps, SeedFolder::Legacy]
        .into_iter()
        .flat_map(|folder| list_folder(&folder.path(maps), folder))
        .collect()
}

fn list_folder(dir: &Path, folder: SeedFolder) -> Vec<SavedSeed> {
    enumerate_seed_files(dir)
        .into_iter()
        .filter_map(|(name, attributes, time)| {
            if attributes & 0x116 != 0
                || RESERVED_SEED_NAMES
                    .iter()
                    .any(|reserved| name.is_ascii_name(reserved.as_bytes()))
            {
                return None;
            }
            // Metadata 0x00597E24 rejects INI load failure before sorting.
            let bytes = read_seed_bytes(dir, &name).ok()?;
            if !metadata_ini_has_section(&bytes) {
                return None;
            }
            let ini = crate::rules::ini_parser::IniFile::from_bytes(&bytes).ok();
            let section = ini
                .as_ref()
                .map_or(crate::rules::ini_parser::IniSection::empty(), |ini| {
                    ini.section_or_empty("RandomMap")
                });
            let players = section.read_int("NumPlayers", 0);
            let dimensions = ini.as_ref().and_then(|_| {
                let options = RmgOptions {
                    num_players: players,
                    width: section.read_int("Width", -1),
                    height: section.read_int("Height", -1),
                    map_type: section.read_int("MapType", -1),
                    ..Default::default()
                };
                if !(2..=super::MAX_PLAYERS).contains(&players)
                    || !(0..=super::MAX_SIZE_OPTION).contains(&options.width)
                    || !(0..=super::MAX_SIZE_OPTION).contains(&options.height)
                    || options.map_type < 0
                {
                    return None;
                }
                let (w, h) = super::MapGeometry::from_options(&options).map_size();
                Some([w as u16, h as u16])
            });
            Some(SavedSeed {
                players,
                dimensions,
                // Read using the full enumeration name; actions use the bounded
                // copy at 0x00597E96, even if the boundary splits an ANSI character.
                file_name: SavedSeedFile {
                    folder,
                    name: name.truncated(32),
                },
                description: super::description::read_description(
                    section,
                    &super::SeedDescription::default(),
                ),
                last_write_time: time,
            })
        })
        .collect()
}

/// Fresh native INI load rejects EOF before its first recognized section
/// (0x00525AFF); a final unterminated header is not processed. This gate covers
/// ordinary SED text. Exotic malformed/BOM line-reader behavior is not certified.
fn metadata_ini_has_section(bytes: &[u8]) -> bool {
    bytes.split_inclusive(|byte| *byte == b'\n').any(|line| {
        if line.last() != Some(&b'\n') {
            return false;
        }
        let start = line
            .iter()
            .position(|byte| *byte > 0x20)
            .unwrap_or(line.len());
        let line = &line[start..];
        line.first() == Some(&b'[') && line.contains(&b']')
    })
}

#[cfg(windows)]
fn enumerate_seed_files(dir: &Path) -> Vec<(NativeFileName, u32, u64)> {
    native_file_name::enumerate(dir, "*.SED")
}

#[cfg(not(windows))]
fn enumerate_seed_files(dir: &Path) -> Vec<(NativeFileName, u32, u64)> {
    let Ok(entries) = crate::util::file_system::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !is_browsable_seed(&name) {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            Some((
                name.into(),
                0,
                metadata
                    .modified()
                    .map(system_time_to_file_time)
                    .unwrap_or_default(),
            ))
        })
        .collect()
}

/// `ares`: Ares.dll is loaded (the game is read the Ares way); see
/// [`RmgOptions::apply_sed`].
pub fn read_browser_seed(
    maps: &Path,
    file: &SavedSeedFile,
    current: &RmgOptions,
    default: &str,
    ares: bool,
) -> std::io::Result<RmgOptions> {
    let bytes = read_seed_bytes(&file.folder.path(maps), &file.name)?;
    options_from_bytes(&bytes, current, default, ares)
}

/// Use the room's seed size limit when listing and loading saved maps.
fn read_seed_bytes(dir: &Path, name: &NativeFileName) -> std::io::Result<Vec<u8>> {
    native_file_name::read_limited(
        dir,
        name,
        crate::map::source::TransferResource::Seed.limit(),
    )
}

/// Save into the player's chosen slot. New claims a fresh filename; only the
/// browser's confirmed Overwrite may replace an existing file.
pub enum SeedWrite {
    New,
    Overwrite,
}

pub fn write_browser_seed(
    maps: &Path,
    file: &SavedSeedFile,
    options: &RmgOptions,
    ares: bool,
    action: SeedWrite,
) -> std::io::Result<()> {
    let dir = file.folder.path(maps);
    file_system::create_dir_all(&dir)?;
    native_file_name::write(
        &dir,
        &file.name,
        &options.to_sed_bytes(ares),
        matches!(action, SeedWrite::Overwrite),
    )
}

pub fn system_time_to_file_time(time: crate::util::time::SystemTime) -> u64 {
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    match time.duration_since(crate::util::time::UNIX_EPOCH) {
        Ok(duration) => UNIX_EPOCH_TICKS
            .saturating_add(u64::try_from(duration.as_nanos() / 100).unwrap_or(u64::MAX)),
        Err(before) => UNIX_EPOCH_TICKS
            .saturating_sub(u64::try_from(before.duration().as_nanos() / 100).unwrap_or(u64::MAX)),
    }
}

/// New's synthetic timestamp comes from GetSystemTime, which has millisecond
/// fields (0x00559806), while file metadata retains full FILETIME precision.
pub fn new_slot_file_time(time: crate::util::time::SystemTime) -> u64 {
    let ticks = system_time_to_file_time(time);
    ticks - ticks % 10_000
}

/// Native availability 0x00559C20 requires at least one non-invalid entry.
pub fn saved_seeds_available(dir: &Path) -> bool {
    list_saved_seeds(dir).iter().any(SavedSeed::is_valid)
}

/// New-file allocation at 0x005592B0. The app supplies the shared UI-thread CRT
/// stream and the original MIX-then-raw availability policy.
pub fn allocate_seed_file_name(
    maps: &Path,
    random: &mut crate::util::legacy_crt_rng::LegacyCrtRng,
    mut in_assets: impl FnMut(&str) -> bool,
) -> std::io::Result<SavedSeedFile> {
    let directory = SeedFolder::RandomMaps.path(maps);
    // The CRT has only 32,768 possible names. A full folder must return
    // control to the browser instead of blocking its input loop.
    for _ in 0..=0xffff {
        let candidate = format!("SAVE{:04X}.SED", random.draw15());
        let name = NativeFileName::from(candidate.as_str());
        if !in_assets(&candidate) && !native_file_name::available(&directory, &name) {
            return Ok(SavedSeedFile::in_random_maps(name));
        }
    }
    Err(std::io::Error::other("no free random map filename"))
}

/// Read a saved seed's options.
///
/// Missing ordinary settings keep the current values. The neutral sliders
/// are omitted when off, so loading a seed restores those to zero instead.
#[cfg(any(test, feature = "test-support"))]
pub fn load_saved_seed(
    path: &Path,
    current: &RmgOptions,
    default_description: &str,
    ares: bool,
) -> std::io::Result<RmgOptions> {
    let bytes = std::fs::read(path)?;
    options_from_bytes(&bytes, current, default_description, ares)
}

fn options_from_bytes(
    bytes: &[u8],
    current: &RmgOptions,
    default_description: &str,
    ares: bool,
) -> std::io::Result<RmgOptions> {
    let ini = crate::rules::ini_parser::IniFile::from_bytes(bytes)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
    if ini.section("RandomMap").is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "missing [RandomMap]",
        ));
    }
    let mut options = current.clone();
    // Unlike the integer keys, Description uses the localized default passed
    // at 0x00597AFD to INIClass__ReadCommaHexUTF16, not the current description.
    options.description = default_description.into();
    options.apply_sed(&ini, ares);
    options.normalize();
    Ok(options)
}

/// Write a saved seed.
#[cfg(any(test, feature = "test-support"))]
pub fn save_saved_seed(path: &Path, options: &RmgOptions, ares: bool) -> std::io::Result<()> {
    std::fs::write(path, options.to_sed_bytes(ares))
}

/// Delete a saved seed.
#[cfg(any(test, feature = "test-support"))]
pub fn delete_saved_seed(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn metadata_requires_a_recognized_complete_section_line() {
        for bytes in [b"".as_slice(), b"plain text\n", b"[RandomMap]"] {
            assert!(!metadata_ini_has_section(bytes));
        }
        for bytes in [b"[RandomMap]\n".as_slice(), b"; comment\r\n[RandomMap]\r\n"] {
            assert!(metadata_ini_has_section(bytes));
        }
    }

    #[test]
    fn reserved_names_are_matched_regardless_of_case() {
        for name in ["RandMap.Sed", "RANDMAP.SED", "randmap.sed", "LastMap.sed"] {
            assert!(is_reserved_seed_name(name), "{name} is reserved");
            assert!(!is_browsable_seed(name), "{name} is not browsable");
        }
    }

    #[test]
    fn only_sed_files_are_browsable() {
        assert!(is_browsable_seed("mymap.sed"));
        assert!(is_browsable_seed("MyMap.SED"));
        assert!(!is_browsable_seed("mymap.map"));
        assert!(!is_browsable_seed("mymap"));
        assert!(!is_browsable_seed("savegame.net"));
    }

    #[test]
    fn listing_a_missing_directory_is_empty_rather_than_an_error() {
        let seeds = list_saved_seeds(Path::new("C:/definitely/not/here"));
        assert!(seeds.is_empty());
        assert!(!saved_seeds_available(Path::new("C:/definitely/not/here")));
    }

    #[test]
    fn a_saved_seed_round_trips_through_disk() {
        let dir = std::env::temp_dir().join("vera20k_saved_seed_roundtrip");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");

        let options = RmgOptions {
            seed: 4242,
            num_players: 6,
            map_type: 3,
            description: "Desert Duel".into(),
            ..Default::default()
        };
        let path = dir.join("SAVE1234.SED");
        save_saved_seed(&path, &options, false).expect("save");

        let listed = list_saved_seeds(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].description, "Desert Duel");
        assert_eq!(listed[0].players, 6);
        let (w, h) = super::super::MapGeometry::from_options(&options).map_size();
        assert_eq!(listed[0].dimensions, Some([w as u16, h as u16]));

        let loaded =
            load_saved_seed(&path, &RmgOptions::default(), "Random Map", false).expect("load");
        assert_eq!(loaded.seed, 4242);
        assert_eq!(loaded.num_players, 6);
        assert_eq!(loaded.map_type, 3);
        assert_eq!(loaded.description, "Desert Duel");

        delete_saved_seed(&path).expect("delete");
        assert!(
            list_saved_seeds(&dir).is_empty(),
            "delete removes the entry"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chooser_and_editor_load_the_same_neutral_sliders() {
        let maps = crate::util::test_fixture::TestDirectory::new("saved-neutral-sliders");
        let editor = RmgOptions {
            seed: 5,
            tech_building_amount: 13,
            derelict_amount: 100,
            damage_amount: 31,
            civilian_amount: 47,
            animal_amount: 57,
            wild_amount: 83,
            ..Default::default()
        };
        let plain = RmgOptions {
            seed: 251,
            num_players: 4,
            tiberium: 35,
            description: "Four corners".into(),
            ..Default::default()
        };
        let mixed = RmgOptions {
            tech_building_amount: 80,
            damage_amount: 60,
            animal_amount: 10,
            ..plain.clone()
        };
        let file = SavedSeedFile::in_random_maps("SAVE0010.SED".into());
        for (saved, action) in [(&plain, SeedWrite::New), (&mixed, SeedWrite::Overwrite)] {
            write_browser_seed(maps.path(), &file, saved, false, action).unwrap();
            for current in [&RmgOptions::default(), &editor] {
                let loaded = read_browser_seed(maps.path(), &file, current, "", false).unwrap();
                assert_eq!(&loaded, saved);
            }
        }
    }

    #[test]
    fn partial_seeds_keep_ordinary_defaults_but_clear_omitted_neutral_sliders() {
        let current = RmgOptions {
            width: 3,
            vegetation: 44,
            urban_areas: true,
            derelict_amount: 100,
            wild_amount: 50,
            ..Default::default()
        };
        let legacy =
            options_from_bytes(b"[RandomMap]\nSeed=0\n", &current, "Legacy", true).unwrap();
        assert_eq!((legacy.derelict_amount, legacy.wild_amount), (0, 0));
        assert_eq!((legacy.width, legacy.vegetation), (3, 44));
        assert!(legacy.urban_areas);

        let bytes = b"[RandomMap]\nSeed=0\nVeraDerelicts=0\nVeraAnimals=150\n";
        let loaded = options_from_bytes(bytes, &current, "Earlier map", true).unwrap();
        assert_eq!((loaded.width, loaded.vegetation), (3, 44));
        assert!(loaded.urban_areas);
        assert_eq!(loaded.description, "Earlier map");
        assert_eq!(loaded.derelict_amount, 0);
        assert_eq!(loaded.animal_amount, 100);
        assert_eq!(loaded.wild_amount, 0);
    }

    #[test]
    fn browser_saves_in_random_maps_and_keeps_a_same_named_older_seed() {
        let base = std::env::temp_dir().join(format!("vera-folders-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let name = "SAVE0042.SED";
        let mut options = RmgOptions {
            seed: 17,
            description: "Earlier map".into(),
            ..Default::default()
        };
        std::fs::write(base.join(name), options.to_sed_bytes(false)).unwrap();
        options.seed = 42;
        options.description = "New map".into();
        let file = SavedSeedFile::in_random_maps(name.into());
        write_browser_seed(&base, &file, &options, false, SeedWrite::New).unwrap();
        assert!(base.join("Random Maps").join(name).is_file());
        let entries = list_saved_seeds(&base);
        assert_eq!(entries.len(), 2);
        for (description, seed) in [("Earlier map", 17), ("New map", 42)] {
            let row = entries
                .iter()
                .find(|row| row.description == description)
                .unwrap();
            let loaded =
                read_browser_seed(&base, &row.file_name, &RmgOptions::default(), "", false)
                    .unwrap();
            assert_eq!(loaded.seed, seed);
        }
        let older = entries
            .iter()
            .find(|row| row.description == "Earlier map")
            .unwrap();
        write_browser_seed(
            &base,
            &older.file_name,
            &options,
            false,
            SeedWrite::Overwrite,
        )
        .unwrap();
        file.delete(&base).unwrap();
        assert_eq!(list_saved_seeds(&base)[0].description, "New map");
        assert_eq!(
            std::fs::read(base.join(name)).unwrap(),
            options.to_sed_bytes(false)
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_working_file_never_appears_in_the_list() {
        let dir = std::env::temp_dir().join("vera20k_saved_seed_reserved");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(dir.join("RandMap.Sed"), b"[RandomMap]\n").expect("write");
        std::fs::write(dir.join("lastmap.sed"), b"[RandomMap]\n").expect("write");
        std::fs::write(
            dir.join("Keeper.sed"),
            b"[RandomMap]\nDescription=4b,65,65,70,65,72,\n",
        )
        .expect("write");

        let listed = list_saved_seeds(&dir);
        assert_eq!(listed.len(), 1, "only the real save is listed: {listed:?}");
        assert_eq!(listed[0].description, "Keeper");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
