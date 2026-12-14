//! Which language the player's own game text is in, and whether it can
//! stand for the language the player chose.
//!
//! A language file's game labels (`GUI:ShortGame`, `NAME:MTNK`) translate the
//! game's string table for players whose game is in another language. A
//! player whose game is already in the chosen language keeps the game's own
//! text, the names its publisher gave, and one whose game is in Traditional
//! Chinese and who chose Simplified gets that text in Simplified characters
//! ([`super::chinese`]). [`super::apply`] decides with [`use_for`].

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use super::Subtags;
use super::chinese::{self, Script};

/// The language a string table is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableLanguage {
    /// The ISO 639 code, such as `zh` or `en`.
    pub language: &'static str,
    /// The ISO 15924 script, where the language is written in more than one:
    /// `Hant` or `Hans` for Chinese, `None` when the text does not tell.
    pub script: Option<&'static str>,
}

/// What the player's game text does for the chosen language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledText {
    /// It is in another language: the language file's game labels replace it.
    Unused,
    /// It is in the chosen language: it answers for its own labels.
    AsIs,
    /// It is in Traditional Chinese and the player chose Simplified: it
    /// answers for its own labels, in Simplified characters.
    ToSimplified,
}

/// The letters of each script a table's texts use.
#[derive(Default)]
struct Letters {
    latin: usize,
    /// Latin letters only Vietnamese uses: ă, đ, ơ, ư and the letters with
    /// a tone mark below or a hook above (U+1EA0-U+1EF9).
    vietnamese: usize,
    han: usize,
    kana: usize,
    hangul: usize,
    thai: usize,
}

impl Letters {
    fn count<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut letters = Self::default();
        for c in texts.into_iter().flat_map(str::chars) {
            match c as u32 {
                0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF => {
                    letters.han += 1;
                }
                0x3040..=0x30FF => letters.kana += 1,
                0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => letters.hangul += 1,
                0x0E00..=0x0E7F => letters.thai += 1,
                0x0102
                | 0x0103
                | 0x0110
                | 0x0111
                | 0x01A0
                | 0x01A1
                | 0x01AF
                | 0x01B0
                | 0x1EA0..=0x1EF9 => {
                    letters.latin += 1;
                    letters.vietnamese += 1;
                }
                _ if c.is_ascii_alphabetic() || (c.is_alphabetic() && (c as u32) < 0x0250) => {
                    letters.latin += 1;
                }
                _ => {}
            }
        }
        letters
    }
}

/// The language of the string table whose texts are `texts`, with the
/// language number in its header (`CsfFile::language`), which only tells
/// apart languages written in Latin letters. `None` when neither tells.
pub fn table_language<'a>(
    texts: impl IntoIterator<Item = &'a str> + Clone,
    header_language: u32,
) -> Option<TableLanguage> {
    let letters = Letters::count(texts.clone());
    let known = |language| {
        Some(TableLanguage {
            language,
            script: None,
        })
    };
    let most = [
        letters.latin,
        letters.han + letters.kana,
        letters.hangul,
        letters.thai,
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    if most == 0 {
        return None;
    }
    if most == letters.han + letters.kana {
        // Japanese writes kana between its Han characters; Chinese has none.
        if letters.kana * 10 > letters.han {
            return known("ja");
        }
        return Some(TableLanguage {
            language: "zh",
            script: chinese::script(texts).map(|script| match script {
                Script::Traditional => "Hant",
                Script::Simplified => "Hans",
            }),
        });
    }
    if most == letters.hangul {
        return known("ko");
    }
    if most == letters.thai {
        return known("th");
    }
    if letters.vietnamese * 20 > letters.latin {
        return known("vi");
    }
    // The game's own language numbers (GetLanguage, 0x734640).
    match header_language {
        0 | 1 => known("en"),
        2 => known("de"),
        3 => known("fr"),
        4 => known("es"),
        5 => known("it"),
        _ => None,
    }
}

/// What a table in `table` does for the language tagged `chosen`: the same
/// language in the same script, or a script the text does not tell, answers
/// as it is; Traditional Chinese answers a Simplified choice converted.
pub fn use_for(chosen: &str, table: Option<TableLanguage>) -> InstalledText {
    let (Some(table), Some(chosen)) = (table, Subtags::of(chosen)) else {
        return InstalledText::Unused;
    };
    if table.language != chosen.language {
        return InstalledText::Unused;
    }
    match (table.script, chosen.script.as_deref()) {
        (Some("Hant"), Some("Hans")) => InstalledText::ToSimplified,
        (Some(have), Some(want)) if have != want => InstalledText::Unused,
        _ => InstalledText::AsIs,
    }
}

#[cfg(all(test, tests_i18n))]
mod tests {
    use super::*;

    fn language(texts: &[&str], header: u32) -> Option<TableLanguage> {
        table_language(texts.iter().copied(), header)
    }

    fn chinese(script: &'static str) -> Option<TableLanguage> {
        Some(TableLanguage {
            language: "zh",
            script: Some(script),
        })
    }

    /// A table's language comes from its letters: Han characters are
    /// Chinese, Traditional or Simplified by the characters only one side
    /// uses, whatever language number the header gives, and Latin letters
    /// follow the header.
    #[test]
    fn a_tables_language_follows_its_letters() {
        let traditional = ["開始遊戲", "簡單的敵人", "坦克 %s", "OK"];
        let simplified = ["开始游戏", "简单的敌人", "坦克 %s", "OK"];
        assert_eq!(language(&traditional, 9), chinese("Hant"));
        assert_eq!(language(&traditional, 0), chinese("Hant"));
        assert_eq!(language(&simplified, 9), chinese("Hans"));
        assert_eq!(
            language(&["火炮", "OK"], 9),
            Some(TableLanguage {
                language: "zh",
                script: None
            })
        );
        let english = ["Start Game", "Easy AI", "Grizzly 坦克"];
        assert_eq!(language(&english, 0).map(|l| l.language), Some("en"));
        assert_eq!(language(&english, 2).map(|l| l.language), Some("de"));
        assert_eq!(language(&english, 9), None);
        assert_eq!(
            language(&["Bắt đầu trò chơi", "Xe tăng"], 0).map(|l| l.language),
            Some("vi")
        );
        assert_eq!(
            language(&["ゲーム開始", "戦車"], 6).map(|l| l.language),
            Some("ja")
        );
        assert_eq!(language(&["게임 시작"], 8).map(|l| l.language), Some("ko"));
        assert_eq!(language(&["123", "$5,000"], 0), None);
    }

    /// The game's text answers a choice in its own language and script;
    /// Traditional answers Simplified converted, never the reverse; a text
    /// that does not tell its script answers either.
    #[test]
    fn the_game_text_serves_its_own_language() {
        let unknown_script = Some(TableLanguage {
            language: "zh",
            script: None,
        });
        let english = Some(TableLanguage {
            language: "en",
            script: None,
        });
        assert_eq!(
            use_for("zh-CN", chinese("Hant")),
            InstalledText::ToSimplified
        );
        assert_eq!(use_for("zh-CN", chinese("Hans")), InstalledText::AsIs);
        assert_eq!(use_for("zh-TW", chinese("Hant")), InstalledText::AsIs);
        assert_eq!(use_for("zh-TW", chinese("Hans")), InstalledText::Unused);
        assert_eq!(use_for("zh-CN", unknown_script), InstalledText::AsIs);
        assert_eq!(use_for("zh-CN", english), InstalledText::Unused);
        assert_eq!(use_for("zh-CN", None), InstalledText::Unused);
        assert_eq!(use_for("en", english), InstalledText::AsIs);
        assert_eq!(use_for("vi", english), InstalledText::Unused);
        assert_eq!(
            use_for(super::super::PSEUDO_LANGUAGE, english),
            InstalledText::Unused
        );
    }
}
