//! Traditional and Simplified Chinese: which of the two a text is written
//! in, and Traditional text in Simplified characters, for a player who
//! chooses 简体中文 with a game in Traditional Chinese ([`super::apply`]).
//!
//! The table is `zh-Hant-Hans.tsv`, from OpenCC's Traditional to Simplified
//! dictionaries (its header gives the source and the license): characters,
//! and phrases that convert as a whole. At each place
//! in a text the longest phrase that starts there converts as a whole, else
//! the character converts alone, as OpenCC's `t2s` does. A few misspellings
//! in the game's own Traditional text convert to what they mean
//! ([`MISSPELLINGS`]), kept apart from the table, which stays as OpenCC's.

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

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Which characters a Chinese text is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Traditional,
    Simplified,
}

struct Table {
    /// Traditional character to its Simplified form, where they differ.
    characters: HashMap<char, char>,
    /// Simplified forms that are no Traditional character's own.
    simplified_only: HashSet<char>,
    phrases: HashMap<&'static str, &'static str>,
    /// The first characters of the phrases, so most places try none.
    phrase_starts: HashSet<char>,
    /// The longest phrase, in characters.
    longest_phrase: usize,
}

impl Table {
    fn parse(text: &'static str) -> Self {
        let mut table = Self {
            characters: HashMap::new(),
            simplified_only: HashSet::new(),
            phrases: HashMap::new(),
            phrase_starts: HashSet::new(),
            longest_phrase: 0,
        };
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let Some((traditional, simplified)) = line.split_once('\t') else {
                continue;
            };
            let mut letters = traditional.chars();
            let (Some(first), mut simplified_letters) = (letters.next(), simplified.chars()) else {
                continue;
            };
            match (letters.next(), simplified_letters.next()) {
                (None, Some(to)) if simplified_letters.next().is_none() => {
                    table.characters.insert(first, to);
                }
                (Some(_), Some(_)) => table.add_phrase(traditional, simplified),
                _ => {}
            }
        }
        table.simplified_only = table
            .characters
            .values()
            .copied()
            .filter(|c| !table.characters.contains_key(c))
            .collect();
        table
    }

    fn add_phrase(&mut self, traditional: &'static str, simplified: &'static str) {
        let Some(first) = traditional.chars().next() else {
            return;
        };
        self.phrases.insert(traditional, simplified);
        self.phrase_starts.insert(first);
        self.longest_phrase = self.longest_phrase.max(traditional.chars().count());
    }
}

/// Misspellings in the game's own Traditional text, each as the game writes
/// it and the Simplified text it means. They convert as phrases, so only
/// where the game writes them so: 纙 alone is another character.
const MISSPELLINGS: [(&str, &str); 3] = [
    // The Bay of Pigs map (NAME:WEEK35): 纙 for 玀, which the table has no
    // entry for.
    ("豬纙灣", "猪猡湾"),
    // The same word in a briefing (BRIEF:SOV02): 儸 for 玀, which the table
    // converts to 㑩.
    ("豬儸", "猪猡"),
    // Xinjiang (WDT:ASIA00): 彊 for 疆, which the table leaves as it is.
    ("新彊", "新疆"),
];

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut table = Table::parse(include_str!("zh-Hant-Hans.tsv"));
    for (traditional, simplified) in MISSPELLINGS {
        table.add_phrase(traditional, simplified);
    }
    table
});

/// Which script `texts` are written in: the one more of their characters
/// belong to only, or `None` when as many belong to each, as with none.
pub fn script<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<Script> {
    let table = &*TABLE;
    let (mut traditional, mut simplified) = (0usize, 0usize);
    for c in texts.into_iter().flat_map(str::chars) {
        if table.characters.contains_key(&c) {
            traditional += 1;
        } else if table.simplified_only.contains(&c) {
            simplified += 1;
        }
    }
    match traditional.cmp(&simplified) {
        std::cmp::Ordering::Greater => Some(Script::Traditional),
        std::cmp::Ordering::Less => Some(Script::Simplified),
        std::cmp::Ordering::Equal => None,
    }
}

/// `text` in Simplified characters; borrowed when nothing in it changes.
pub fn to_simplified(text: &str) -> Cow<'_, str> {
    let table = &*TABLE;
    if !text
        .chars()
        .any(|c| table.characters.contains_key(&c) || table.phrase_starts.contains(&c))
    {
        return Cow::Borrowed(text);
    }
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let end_of = |index: usize| letters.get(index).map_or(text.len(), |&(at, _)| at);
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(&(start, c)) = letters.get(index) {
        let longest = table.longest_phrase.min(letters.len() - index);
        let phrase = table
            .phrase_starts
            .contains(&c)
            .then(|| {
                (2..=longest).rev().find_map(|length| {
                    let simplified = table.phrases.get(&text[start..end_of(index + length)])?;
                    Some((length, *simplified))
                })
            })
            .flatten();
        match phrase {
            Some((length, simplified)) => {
                out.push_str(simplified);
                index += length;
            }
            None => {
                out.push(table.characters.get(&c).copied().unwrap_or(c));
                index += 1;
            }
        }
    }
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

#[cfg(all(test, tests_i18n))]
mod tests {
    use super::*;

    /// Characters convert one by one, a phrase converts as a whole where its
    /// characters alone would not, the longest phrase wins, and text with
    /// nothing to convert comes back as it was.
    #[test]
    fn traditional_text_converts_to_simplified() {
        assert_eq!(to_simplified("開始遊戲"), "开始游戏");
        assert_eq!(to_simplified("簡單的敵人"), "简单的敌人");
        // 乾 alone is 干 (dry), but stays 乾 in 乾坤; 瞭 alone stays 瞭,
        // but 一目瞭然 is 一目了然.
        assert_eq!(to_simplified("乾燥"), "干燥");
        assert_eq!(to_simplified("乾坤"), "乾坤");
        assert_eq!(to_simplified("乾坤一擲"), "乾坤一掷");
        assert_eq!(to_simplified("看得一目瞭然。"), "看得一目了然。");
        // The longest phrase wins: 陰沈沈 over 陰沈.
        assert_eq!(to_simplified("天陰沈沈的"), "天阴沉沉的");
        // Letters, numbers and formats pass through.
        assert_eq!(to_simplified("%d 個單位，價值 $%d"), "%d 个单位，价值 $%d");
        assert!(matches!(to_simplified("Tank 坦克 %s"), Cow::Borrowed(_)));
        assert_eq!(to_simplified(""), "");
    }

    /// The game's misspellings convert to the words they mean, only as the
    /// game writes them: the misspelt characters alone convert as the table
    /// has them.
    #[test]
    fn the_games_misspellings_convert_to_what_they_mean() {
        assert_eq!(to_simplified("豬纙灣（2-6）"), "猪猡湾（2-6）");
        assert_eq!(
            to_simplified("你要向那群資本主義的豬儸發動攻擊"),
            "你要向那群资本主义的猪猡发动攻击"
        );
        assert_eq!(to_simplified("新彊"), "新疆");
        assert_eq!(to_simplified("纙"), "纙");
        assert_eq!(to_simplified("儸"), "㑩");
        assert_eq!(to_simplified("彊"), "彊");
    }

    /// A table in Traditional characters reads as Traditional, one in
    /// Simplified as Simplified, and one with no telling characters (English,
    /// or characters both share) as neither.
    #[test]
    fn the_script_follows_the_characters_only_one_side_uses() {
        assert_eq!(
            script(["開始遊戲", "簡單的敵人", "坦克"]),
            Some(Script::Traditional)
        );
        assert_eq!(
            script(["开始游戏", "简单的敌人", "坦克"]),
            Some(Script::Simplified)
        );
        assert_eq!(script(["Start Game", "Easy AI"]), None);
        assert_eq!(script(["火炮", "步兵"]), None);
        // The majority decides a table that mixes the two.
        assert_eq!(script(["遊戲遊戲", "游戏"]), Some(Script::Traditional));
    }
}
