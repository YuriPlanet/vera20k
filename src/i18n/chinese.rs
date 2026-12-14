//! Traditional and Simplified Chinese: which of the two a text is written
//! in, and Traditional text in Simplified characters, for a player who
//! chooses 简体中文 with a game in Traditional Chinese ([`super::apply`]).
//!
//! The table is `zh-Hant-Hans.tsv`, from OpenCC's Traditional to Simplified
//! dictionaries (its header gives the source and the license): characters,
//! and phrases that convert as a whole. At each place
//! in a text the longest phrase that starts there converts as a whole, else
//! the character converts alone, as OpenCC's `t2s` does. The table stays as
//! OpenCC's; kept apart from it are a few characters and phrases it converts
//! wrongly for the game's text ([`CHARACTERS`], [`PHRASES`]), and the
//! misspellings in that text, which convert to what they mean
//! ([`MISSPELLINGS`]).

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

/// Taiwan forms that the table keeps as they are, though GB2312, and so
/// Simplified text, lacks them: each with the character Simplified text
/// writes for it. They count as Traditional when telling the scripts apart
/// ([`script`]); the characters they become, which Traditional text uses
/// too, count as neither.
const CHARACTERS: [(char, char); 3] = [
    // 砲 for 炮, a gun, in 43 of the game's lines: 榴彈砲 (NAME:HOWI),
    // 防空砲, 巨砲, 光稜砲.
    ('砲', '炮'),
    // 牠 for 它, an animal (VOX:CEVAU17: 牠們, the Soviet dogs).
    ('牠', '它'),
    // 揹 for 背, to carry on the back (VOX:CSOFU18).
    ('揹', '背'),
];

/// Phrases whose characters the table converts wrongly one by one: the
/// Traditional character stands for two Simplified ones, and the table
/// gives the other.
const PHRASES: [(&str, &str); 12] = [
    // 著 after a verb is 着, but 著 stays in 顯著, 著名 and 著作, which is
    // what the table gives it alone. Only these phrases, the ones the game
    // writes, change it.
    ("沿著", "沿着"),
    ("威脅著", "威胁着"),
    ("帶著", "带着"),
    ("看著", "看着"),
    ("流傳著", "流传着"),
    ("活著", "活着"),
    ("試著", "试着"),
    ("綁著", "绑着"),
    ("有著", "有着"),
    ("拿著", "拿着"),
    ("盯著", "盯着"),
    // 沈 is 沉 in 低沈, as the table has it in 擊沈 and 沈睡; alone it stays
    // 沈, the surname.
    ("低沈", "低沉"),
];

/// Misspellings in the game's own Traditional text, each as the game writes
/// it and the Simplified text it means. They convert as phrases, so only
/// where the game writes them so: 纙 alone is another character.
const MISSPELLINGS: [(&str, &str); 15] = [
    // The Bay of Pigs map (NAME:WEEK35): 纙 for 玀, which the table has no
    // entry for.
    ("豬纙灣", "猪猡湾"),
    // The same word in a briefing (BRIEF:SOV02): 儸 for 玀, which the table
    // converts to 㑩.
    ("豬儸", "猪猡"),
    // Xinjiang (WDT:ASIA00): 彊 for 疆, which the table leaves as it is.
    ("新彊", "新疆"),
    // Israel (WOL:LOCALE17): 比 for 以.
    ("比色列", "以色列"),
    // The Siberian wastes (NAME:SIBERIAN): 員 for 原.
    ("荒員", "荒原"),
    // Words written twice: "connecting to other players"
    // (GUI:CONNECTINGTOPLAYERS), "must" (MSG:PLANNINGMODEHETEROSEL).
    ("連線至至", "连线至"),
    ("必須必須", "必须"),
    // 機動機動車 for 機動基地車, the MCV, as the game calls it elsewhere
    // (MISSION:TRN02A).
    ("機動機動車", "机动基地车"),
    // An M for the comma (TXT_DISCON_ABORT).
    ("斷線M此", "断线，此"),
    // 安並控制 for 安撫並控制, "tamed and controlled" the giant squid
    // (VOX:CEVAU10).
    ("安並控制", "安抚并控制"),
    // 甘脆 for 乾脆, "just" (VOX:MSBYU05).
    ("甘脆", "干脆"),
    // 是 for 師, an engineer (MISSION:FUEGO).
    ("使用工程是", "使用工程师"),
    // 模示 for 模式, the display mode (GUI:CONFIRMMODECHANGE).
    ("顯示模示", "显示模式"),
    // 設整 for 設定, the settings (TXT_NO_EC_ENABLE_RESPONSE).
    ("設整", "设定"),
    // 蜂湧 for 蜂擁, to swarm (VOX:MS5SO03), which the table would give as
    // 蜂涌.
    ("蜂湧", "蜂拥"),
];

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut table = Table::parse(include_str!("zh-Hant-Hans.tsv"));
    // After the parse, which sets the Simplified-only characters: 炮, 它
    // and 背 are Traditional too.
    table.characters.extend(CHARACTERS);
    for (traditional, simplified) in PHRASES.into_iter().chain(MISSPELLINGS) {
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
        assert_eq!(to_simplified("連線至至其他玩家"), "连线至其他玩家");
        assert_eq!(
            to_simplified("移動您的機動機動車進入開闊的地方"),
            "移动您的机动基地车进入开阔的地方"
        );
        assert_eq!(
            to_simplified("自錦標賽中斷線M此遊戲將判定您輸了"),
            "自锦标赛中断线，此游戏将判定您输了"
        );
        assert_eq!(to_simplified("西伯利亞荒員"), "西伯利亚荒原");
        assert_eq!(to_simplified("比色列"), "以色列");
        assert_eq!(to_simplified("馬上蜂湧而至。"), "马上蜂拥而至。");
        assert_eq!(to_simplified("纙"), "纙");
        assert_eq!(to_simplified("儸"), "㑩");
        assert_eq!(to_simplified("彊"), "彊");
        assert_eq!(to_simplified("至至"), "至至");
        assert_eq!(to_simplified("員"), "员");
        assert_eq!(to_simplified("湧"), "涌");
    }

    /// The Taiwan forms the table keeps convert to the characters Simplified
    /// text writes, and tell a text is Traditional; the characters they
    /// become, which Traditional text uses too, tell neither.
    #[test]
    fn taiwan_forms_convert_to_their_simplified_characters() {
        assert_eq!(to_simplified("榴彈砲"), "榴弹炮");
        assert_eq!(
            to_simplified("長程砲火展開沿岸砲轟"),
            "长程炮火展开沿岸炮轰"
        );
        assert_eq!(
            to_simplified("牠們可以迅速嗅出我方間諜"),
            "它们可以迅速嗅出我方间谍"
        );
        assert_eq!(to_simplified("替您揹他們"), "替您背他们");
        assert_eq!(script(["砲"]), Some(Script::Traditional));
        assert_eq!(script(["炮", "它", "背"]), None);
    }

    /// 著 after a verb converts to 着 in the phrases the game writes, and
    /// stays 著 elsewhere, as in 顯著 and 著名; 沈 is 沉 in 低沈 and stays
    /// 沈 alone.
    #[test]
    fn a_character_with_two_simplified_forms_converts_by_its_phrase() {
        assert_eq!(
            to_simplified("沿著北歐海岸展開攻擊"),
            "沿着北欧海岸展开攻击"
        );
        assert_eq!(
            to_simplified("蘇聯軍隊威脅著亞特蘭大"),
            "苏联军队威胁着亚特兰大"
        );
        assert_eq!(to_simplified("帶著他的研究資料"), "带着他的研究资料");
        assert_eq!(to_simplified("譚雅得活著才行！"), "谭雅得活着才行！");
        assert_eq!(to_simplified("背上捆綁著推進器"), "背上捆绑着推进器");
        assert_eq!(to_simplified("這裡，拿著。"), "这里，拿着。");
        assert_eq!(to_simplified("取得顯著的進展"), "取得显著的进展");
        assert_eq!(to_simplified("著名的著作"), "著名的著作");
        assert_eq!(to_simplified("著"), "著");
        assert_eq!(
            to_simplified("（低沈地說）聽命，同志！"),
            "（低沉地说）听命，同志！"
        );
        assert_eq!(to_simplified("沈"), "沈");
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
