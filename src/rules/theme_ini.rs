//! Immutable Theme catalog shared by playback and trigger operand reads.
//!
//! Native ThemeClass::ReadINI720590/Fill720480/Scan7207F0 establish the YR
//! prefix. VERA appends the other edition's songs after that prefix (RA2's
//! `THEME.INI` in Yuri's Revenge, YR's `THEMEMD.INI` in RA2 Mode);
//! [`ThemeCatalog::edition_len`] marks where they start. They play only when
//! the player ticks Mix Edition Playlists (`[VERA] MixEditionPlaylists=`), so
//! by default each edition plays its own songs, as the original games do.
//! The process audio owner selects this once after neutral archive registration;
//! physical playback and scenario-specific side admission remain with that owner.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::assets::asset_manager::AssetManager;
use crate::assets::{aud_file, opus_file};
use crate::rules::ini_parser::{IniFile, IniSection};

const RA2_THEME_INI_NAME: &str = "theme.ini";
const YR_THEME_INI_NAME: &str = "thememd.ini";

/// The other edition's theme INI, whose songs follow the edition's own:
/// YR's `THEMEMD.INI` after RA2's `THEME.INI`, otherwise RA2's.
fn other_edition_theme_ini(theme_ini: &str) -> &'static str {
    if theme_ini.eq_ignore_ascii_case(RA2_THEME_INI_NAME) {
        YR_THEME_INI_NAME
    } else {
        RA2_THEME_INI_NAME
    }
}

/// One `[Themes]` entry (native 0x290-byte record, ctor inside `0x00720590`,
/// reader `0x00720480`, scan `0x007207F0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEntry {
    /// `[Themes]` value = section key (+0x000). `From_Name` matches this only.
    pub key: String,
    /// `Sound=` with leading `$`/`#` stripped (+0x100); `.WAV` appended at play.
    pub sound: String,
    /// `Name=` CSF key for the native localized +0x200 display name. B8's
    /// projection resolves it using the process CSF, with a 63-UTF16-unit cap.
    pub name_key: String,
    /// Whole seconds from the track's metadata, independent of
    /// physical playback length (especially for IMA ADPCM music).
    pub duration_seconds: u32,
    /// `Scenario=` (+0x280, default 0).
    pub scenario: i32,
    /// `Normal=` (+0x288, default yes).
    pub normal: bool,
    /// `Repeat=` (+0x289, default no). Keyed by entry, never by `Sound=` stem.
    pub repeat: bool,
    /// `Side=` name (+0x28C holds the resolved index; default -1 = any side).
    pub side_name: Option<String>,
    /// A retail WAV, a VERA Opus override or a playable AUD fallback.
    pub available: bool,
}

/// Process-selected membership/order. A selected empty catalog is final too.
#[derive(Debug)]
pub struct ThemeCatalog {
    entries: Vec<ThemeEntry>,
    /// VERA: the lowercased `Sound=` stems the scan found a `<stem>.opus`
    /// override for (docs/en/opus-audio.md). Empty for retail data, whose
    /// playback then never looks for one.
    opus_sounds: Arc<BTreeSet<String>>,
    /// How many leading entries came from the edition's own theme INI; the
    /// rest are the other edition's appended songs.
    edition_len: usize,
}

impl ThemeCatalog {
    /// ReadINI720590 + Scan7207F0, then the other edition's appended songs.
    /// Select independently so RA2 cannot replace YR lifecycle sections.
    pub fn select(assets: &AssetManager) -> Self {
        let mut opus_sounds = BTreeSet::new();
        let mut entries =
            crate::rules::retail_sources::select_ini(assets, assets.ini_roots().theme())
                .map_or_else(|_| Vec::new(), |selected| catalog_from_ini(&selected.ini));
        scan_catalog_availability(&mut entries, assets, &mut opus_sounds);
        let edition_len = entries.len();
        let other = other_edition_theme_ini(assets.ini_roots().theme());
        if let Ok(selected) = crate::rules::retail_sources::select_ini(assets, other) {
            let mut other_entries = catalog_from_ini(&selected.ini);
            scan_catalog_availability(&mut other_entries, assets, &mut opus_sounds);
            for entry in other_entries {
                if entry.normal
                    && entry.available
                    && !entries
                        .iter()
                        .any(|existing| existing.key.eq_ignore_ascii_case(&entry.key))
                {
                    entries.push(entry);
                }
            }
        }
        Self {
            entries,
            opus_sounds: Arc::new(opus_sounds),
            edition_len,
        }
    }

    /// The `Sound=` stems (lowercased) whose song plays from `<stem>.opus`,
    /// shared with the players that prepare songs from this catalog.
    pub fn opus_sounds(&self) -> &Arc<BTreeSet<String>> {
        &self.opus_sounds
    }

    pub fn entries(&self) -> &[ThemeEntry] {
        &self.entries
    }

    /// The entries read from the edition's own theme INI (`THEMEMD.INI` in
    /// Yuri's Revenge, `THEME.INI` in RA2 Mode), the prefix native's catalog
    /// holds. Entries past it are the other edition's appended songs; they
    /// keep their indices either way, so trigger operands resolve the same for
    /// every player.
    pub fn edition_len(&self) -> usize {
        self.edition_len
    }

    pub fn entry(&self, index: i32) -> Option<&ThemeEntry> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.entries.get(index))
    }

    /// ThemeClass::From_Name721210, original instruction listing: raw section
    /// key compared by stricmp7C8D20, first match; empty/unknown returns -1.
    /// Availability, Normal and playback gates do not participate.
    #[expect(clippy::wrong_self_convention, reason = "native ThemeClass::From_Name")]
    pub fn from_name(&self, name: &str) -> i32 {
        if name.is_empty() {
            return -1;
        }
        self.entries
            .iter()
            .position(|entry| entry.key.eq_ignore_ascii_case(name))
            .map_or(-1, |index| index as i32)
    }

    /// The catalog as it stands when Scan `0x007207F0` never ran: its gate
    /// (`0x007207F0..0x0072081B`) needs ScoresPresent, an output device and
    /// no `-X…Q` (`0x00A8ED64`), and without it every entry keeps the
    /// constructor's unavailable flag and zero length. Membership, which
    /// trigger operands read through `from_name`, does not change.
    pub fn without_scan(mut self) -> Self {
        for entry in &mut self.entries {
            entry.available = false;
            entry.duration_seconds = 0;
        }
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_entries_for_test(entries: Vec<ThemeEntry>) -> Self {
        Self::from_edition_and_appended_for_test(entries, Vec::new())
    }

    /// A catalog whose `appended` entries follow the edition's own, as the
    /// other edition's songs do.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_edition_and_appended_for_test(
        mut entries: Vec<ThemeEntry>,
        appended: Vec<ThemeEntry>,
    ) -> Self {
        let edition_len = entries.len();
        entries.extend(appended);
        Self {
            entries,
            opus_sounds: Arc::default(),
            edition_len,
        }
    }
}

fn find_section<'a>(ini: &'a IniFile, name: &str) -> Option<&'a IniSection> {
    ini.section(name).or_else(|| {
        ini.section_names()
            .into_iter()
            .find(|candidate| candidate.eq_ignore_ascii_case(name))
            .and_then(|candidate| ini.section(candidate))
    })
}

/// The catalog and player both prefer the retail WAV to VERA's AUD fallback.
pub fn theme_files(sound: &str) -> [String; 2] {
    [format!("{sound}.wav"), format!("{sound}.aud")]
}

/// Opus overrides take priority. Use shared file handles so the browser can
/// release each song after reading its metadata.
fn scan_catalog_availability(
    entries: &mut [ThemeEntry],
    assets: &AssetManager,
    opus_sounds: &mut BTreeSet<String>,
) {
    for entry in entries {
        if entry.sound.is_empty() {
            continue;
        }
        if let Some(opus) = assets.get_shared(&opus_file::override_name(&entry.sound)) {
            entry.available = true;
            entry.duration_seconds = opus_file::duration_seconds(&opus).unwrap_or(0);
            opus_sounds.insert(entry.sound.to_ascii_lowercase());
            continue;
        }
        let [wav, aud] = theme_files(&entry.sound);
        if let Some(file) = assets.get_shared(&wav) {
            // Retail tests file presence even when the header is unreadable.
            entry.available = true;
            entry.duration_seconds = crate::assets::wav_file::WavFile::parse(&file)
                .and_then(|wav| wav.native_duration_seconds())
                .unwrap_or(0);
        } else if let Some(file) = assets.get_shared(&aud)
            && let Some(seconds) = aud_file::duration_seconds(&file)
        {
            entry.available = true;
            entry.duration_seconds = seconds;
        }
    }
}

/// Installer diagnostics use the playlist's own catalog and availability scan,
/// without initializing an audio device or decoding whole songs.
pub fn missing_install_music(assets: &AssetManager) -> Vec<String> {
    let mut missing = Vec::new();
    let theme_ini = assets.ini_roots().theme();
    for name in [theme_ini, other_edition_theme_ini(theme_ini)] {
        let selected = match crate::rules::retail_sources::select_ini(assets, name) {
            Ok(selected) => selected,
            Err(error) => {
                if name == theme_ini {
                    missing.push(format!("{name}: {error}"));
                }
                continue;
            }
        };
        let mut entries = catalog_from_ini(&selected.ini);
        // A `.opus` override counts as the track (docs/en/opus-audio.md).
        scan_catalog_availability(&mut entries, assets, &mut BTreeSet::new());
        for entry in entries {
            if entry.sound.is_empty() {
                continue;
            }
            let wav = format!("{}.wav", entry.sound);
            if !entry.available {
                let issue = format!("{wav}: music track unavailable");
                if !missing.contains(&issue) {
                    missing.push(issue);
                }
            }
        }
    }
    missing
}

/// Catalog load `0x00720590`: every non-empty `[Themes]` value in source
/// order becomes an entry keyed by that value (duplicates re-read the existing
/// entry); `0x00720480` fills the section fields with the ctor defaults
/// (Normal=1, Repeat=0, Scenario=0, Side=-1, Sound="").
pub fn catalog_from_ini(ini: &IniFile) -> Vec<ThemeEntry> {
    let mut entries: Vec<ThemeEntry> = Vec::new();
    let Some(themes) = ini.section("Themes") else {
        return entries;
    };
    // Each entry through ReadString(0x20) (`0x007205DE`).
    for entry_name in themes.keys() {
        let Some(key) = themes.read_name(entry_name, 0x20) else {
            continue;
        };
        let existing = entries
            .iter()
            .position(|entry| entry.key.eq_ignore_ascii_case(key));
        let index = match existing {
            Some(index) => index,
            None => {
                entries.push(ThemeEntry {
                    key: key.to_string(),
                    sound: String::new(),
                    name_key: String::new(),
                    duration_seconds: 0,
                    scenario: 0,
                    normal: true,
                    repeat: false,
                    side_name: None,
                    available: false,
                });
                entries.len() - 1
            }
        };
        let entry = &mut entries[index];
        let Some(section) = find_section(ini, &entry.key) else {
            continue;
        };
        // `0x00720480`: ReadString 0x100 over an empty default, then
        // ReadInt/ReadBool over each field and the side-name read
        // (`0x004756F0`, 0x80 bytes).
        entry.sound = section
            .read_string("Sound", "", 0x100)
            .trim_start_matches(['$', '#'])
            .to_string();
        entry.scenario = section.read_int("Scenario", entry.scenario);
        entry.normal = section.read_bool("Normal", entry.normal);
        entry.repeat = section.read_bool("Repeat", entry.repeat);
        if let Some(side) = section.read_name("Side", 0x80) {
            entry.side_name = Some(side.to_string());
        }
        if entry.normal {
            // The string-table label read `0x00529160` copies up to 0x3FF bytes.
            entry.name_key = section.read_string("Name", "", 0x400);
        }
    }
    entries
}

#[cfg(all(test, tests_rules_o_z))]
mod edition_tests {
    use super::other_edition_theme_ini;

    /// Each edition appends the other's songs: RA2 after YR, YR after RA2.
    #[test]
    fn each_edition_appends_the_other_editions_theme_ini() {
        assert_eq!(other_edition_theme_ini("thememd.ini"), "theme.ini");
        assert_eq!(other_edition_theme_ini("THEMEMD.INI"), "theme.ini");
        assert_eq!(other_edition_theme_ini("theme.ini"), "thememd.ini");
        assert_eq!(other_edition_theme_ini("THEME.INI"), "thememd.ini");
        // A mod's own theme root keeps RA2's songs behind it, as before.
        assert_eq!(other_edition_theme_ini("music-custom.ini"), "theme.ini");
    }
}
