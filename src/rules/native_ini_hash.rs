//! The Rules, AI and Art INI hashes a network game compares
//! (`[0xB77E00]`/`[0xB77E08]`/`[0xB77E04]` for WOL, written by the WOL
//! reset `0x00780110` at `0x0078068E..0x007806B2`; `[0xAC026C..0xAC0274]`
//! for LAN, written at `LANLobby__Run` `0x005DC35A..0x005DC37D`).
//!
//! Every input is a process-lifetime INI object: the startup-selected rules
//! root `[0x887048]`, AIMD `0x887128` (loaded once, digest-checked), the
//! mode INIs `0x005D67B0` caches, CoopCampMD (latched once in
//! `[0xB053B4]`/`[0xB053B8]`) and ARTMD, which `0x00679EE0` re-reads fresh
//! before its hash. The hashes are therefore the same at every computation
//! in one process.
//!
//! VERA: each file's CRC is also held against the original game's
//! ([`NativeIniCrcs::not_original`]), so a game whose own files keep it out
//! of the original game's rooms can name them.

use crate::rules::ini_parser::IniFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeIniHashes {
    /// `0x00679D90`.
    pub rules: u32,
    /// `0x00679ED0`.
    pub ai: u32,
    /// `0x00679EC0`.
    pub art: u32,
}

impl NativeIniHashes {
    /// `[0xB77E04] ^ [0xB77E08] ^ [0xB77E00]`, the hash exInfo publishes
    /// (`0x0077E7A0`) and admission compares (`0x0079BB16..0x0079BBAE`).
    pub fn combined(&self) -> i32 {
        (self.art ^ self.ai ^ self.rules) as i32
    }
}

/// GetCRC (`0x00476D80`) of each INI the [`NativeIniHashes`] read, before
/// `0x00679D90` adds the rules terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeIniCrcs {
    /// The rules root (`0x00679DA5`).
    pub rules_root: u32,
    /// The mode INIs of the ids `1..=count`, in id order (`0x00679DD2`).
    pub modes: Vec<u32>,
    /// CoopCampMD (`0x00679E4D`), `None` when it did not load.
    pub cooperative: Option<u32>,
    /// AIMD after its digest-checked load (`0x00679ED0`).
    pub ai: u32,
    /// ARTMD (`0x00679EC0`).
    pub art: u32,
}

/// One INI the hashes read ([`NativeIniCrcs::not_original`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeIni {
    RulesRoot,
    /// The mode roster, which names more or fewer modes than the original
    /// game's nine.
    ModeRoster,
    /// The mode INI of this id.
    Mode(i32),
    Cooperative,
    Ai,
    Art,
}

/// VERA: the CRCs of the original game's files: Yuri's Revenge with its
/// 1.001 patch, as retail installs ship it. `0x00476D80` executed on the
/// retail files with the game's load arguments
/// (`tools/storage_oracle/ini_crc.json`, its composite run).
struct OriginalCrcs {
    rules_root: u32,
    modes: [u32; 9],
    cooperative: u32,
    ai: u32,
    art: u32,
}

const ORIGINAL: OriginalCrcs = OriginalCrcs {
    rules_root: 1_495_999_151,
    modes: [
        983_498_540,
        2_638_512_693,
        215_891_646,
        3_531_810_957,
        4_148_280_286,
        2_753_766_925,
        2_884_981_489,
        504_274_563,
        3_571_027_598,
    ],
    cooperative: 3_497_705_931,
    ai: 2_492_678_718,
    art: 4_072_061_547,
};

impl NativeIniCrcs {
    /// `rules_root` and `art` are the fresh loads; `ai` is AIMD as loaded,
    /// its `[Digest]` still present. `mode_inis` holds the mode INIs of the
    /// ids `1..=count` in id order (`0x005D5ED0`, `0x005D5F30`), an empty
    /// INI for a mode whose file is missing. `cooperative` is CoopCampMD,
    /// `None` when it did not load (the term is then 0).
    pub fn compute<'a>(
        rules_root: &IniFile,
        mode_inis: impl IntoIterator<Item = &'a IniFile>,
        cooperative: Option<&IniFile>,
        ai: &IniFile,
        art: &IniFile,
    ) -> Self {
        Self {
            rules_root: rules_root.native_crc(),
            modes: mode_inis.into_iter().map(IniFile::native_crc).collect(),
            cooperative: cooperative.map(IniFile::native_crc),
            ai: ai.digest_checked_crc(),
            // VERA: without VERA's drawing keys, as the art digest
            // (`art_data::art_native_crc`), so a picture or model pack's art
            // INI opens the same rooms as the original's. Retail art holds
            // none of them: its CRC is GetCRC's (`0x00476D80`).
            art: crate::rules::art_data::art_native_crc(art),
        }
    }

    pub fn hashes(&self) -> NativeIniHashes {
        // 0x00679D90: the three terms are 32-bit wrapping adds.
        let rules = self
            .modes
            .iter()
            .fold(self.rules_root, |sum, mode| sum.wrapping_add(*mode))
            .wrapping_add(self.cooperative.unwrap_or(0));
        NativeIniHashes {
            rules,
            ai: self.ai,
            art: self.art,
        }
    }

    pub(crate) fn original_rules_and_art_crcs() -> (u32, u32) {
        (ORIGINAL.rules_root, ORIGINAL.art)
    }

    /// VERA: the INIs whose CRC is not the original game's, in the order
    /// the hashes read them. A game with any has another join hash than the
    /// original game, so neither can join the other's rooms.
    pub fn not_original(&self) -> Vec<NativeIni> {
        let mut differ = Vec::new();
        if self.rules_root != ORIGINAL.rules_root {
            differ.push(NativeIni::RulesRoot);
        }
        if self.modes.len() == ORIGINAL.modes.len() {
            differ.extend(
                (1..)
                    .zip(self.modes.iter().zip(ORIGINAL.modes))
                    .filter(|(_, (crc, original))| **crc != *original)
                    .map(|(id, _)| NativeIni::Mode(id)),
            );
        } else {
            differ.push(NativeIni::ModeRoster);
        }
        if self.cooperative != Some(ORIGINAL.cooperative) {
            differ.push(NativeIni::Cooperative);
        }
        if self.ai != ORIGINAL.ai {
            differ.push(NativeIni::Ai);
        }
        if self.art != ORIGINAL.art {
            differ.push(NativeIni::Art);
        }
        differ
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::{NativeIni, NativeIniCrcs};
    use crate::rules::ini_parser::IniFile;

    fn corpus() -> serde_json::Value {
        serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/ini_crc.json",
        ))
        .expect("native INI CRC corpus")
    }

    /// The production reader over a retail file as native loads it.
    fn retail(name: &str) -> Option<IniFile> {
        let bytes = crate::rules::retail_ini_fixture::retail_ini_bytes(&name.to_ascii_lowercase())
            .or_else(|| crate::rules::retail_ini_fixture::retail_ini_bytes(name))?;
        Some(IniFile::from_bytes(&bytes).expect("retail INI"))
    }

    #[test]
    fn synthetic_controls_hash_as_native_get_crc() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            for case in corpus()["synthetic"]
                .as_array()
                .expect("synthetic controls")
            {
                // Ares's `INIClass_Parse_Override` (`0x5260D9`) keeps only the later
                // of two equal keys; this control records the vanilla reader.
                if ares_way && case["name"] == "duplicate_key" {
                    continue;
                }
                let ini = if case["absent"].as_bool() == Some(true) {
                    IniFile::empty()
                } else {
                    let input = case["input"].as_str().expect("input text");
                    IniFile::from_bytes(&crate::util::native_string::narrow_widened(input)).unwrap()
                };
                assert_eq!(
                    ini.native_crc(),
                    case["crc_unsigned"].as_u64().unwrap() as u32,
                    "{}",
                    case["name"]
                );
            }
        }
    }

    /// `0x00476D80` executed on each retail file with the game's
    /// `ReadCCFile` arguments, against the production reader.
    #[test]
    fn retail_files_hash_as_native_get_crc() {
        for case in corpus()["retail"].as_array().expect("retail controls") {
            let name = case["file"].as_str().unwrap();
            let Some(ini) = retail(name) else {
                return;
            };
            let crc = if case["digest_argument"].as_i64() == Some(1) {
                ini.digest_checked_crc()
            } else {
                ini.native_crc()
            };
            assert_eq!(crc, case["crc_unsigned"].as_u64().unwrap() as u32, "{name}");
        }
    }

    /// `0x00679D90`, `0x00679ED0` and `0x00679EC0` executed natively over
    /// the retail files.
    #[test]
    fn retail_composite_matches_the_native_run() {
        let corpus = corpus();
        let Some(rules) = retail("RULESMD.INI") else {
            return;
        };
        let modes = corpus["modes"].as_object().expect("mode files");
        let mode_inis: Vec<IniFile> = (1..=modes.len())
            .map(|id| retail(modes[&id.to_string()]["file"].as_str().unwrap()).unwrap())
            .collect();
        let hashes = NativeIniCrcs::compute(
            &rules,
            &mode_inis,
            retail("COOPCAMPMD.INI").as_ref(),
            &retail("AIMD.INI").unwrap(),
            &retail("ARTMD.INI").unwrap(),
        )
        .hashes();
        let composite = &corpus["composite"];
        let value = |key: &str| composite[key]["unsigned"].as_u64().unwrap() as u32;
        assert_eq!(
            (hashes.rules, hashes.ai, hashes.art),
            (value("rules"), value("ai"), value("art"))
        );
        assert_eq!(
            hashes.combined(),
            composite["rules_xor_ai_xor_art"]["signed"]
                .as_i64()
                .unwrap() as i32
        );
    }

    /// The original game's files are the ones the native composite run
    /// read, file by file: none of them differs, and another rules root or
    /// a missing mode is named.
    #[test]
    fn the_original_game_is_the_native_runs_files() {
        let corpus = corpus();
        let composite = &corpus["composite"];
        let crc = |row: &serde_json::Value| row["crc_unsigned"].as_u64().unwrap() as u32;
        let components = composite["components"].as_array().unwrap();
        let component = |name: &str| components.iter().find(|row| row["component"] == name);
        let mut modes: Vec<_> = components
            .iter()
            .filter(|row| row["component"] == "mode")
            .collect();
        modes.sort_by_key(|row| row["mode"].as_u64());
        let mut original = NativeIniCrcs {
            rules_root: crc(component("rules").unwrap()),
            modes: modes.into_iter().map(crc).collect(),
            cooperative: component("coopcamp").map(crc),
            ai: composite["ai"]["unsigned"].as_u64().unwrap() as u32,
            art: composite["art"]["unsigned"].as_u64().unwrap() as u32,
        };
        assert_eq!(original.not_original(), []);
        assert_eq!(
            original.hashes().combined(),
            composite["rules_xor_ai_xor_art"]["signed"]
                .as_i64()
                .unwrap() as i32
        );
        original.rules_root ^= 1;
        original.modes.pop();
        assert_eq!(
            original.not_original(),
            [NativeIni::RulesRoot, NativeIni::ModeRoster]
        );
    }
}
