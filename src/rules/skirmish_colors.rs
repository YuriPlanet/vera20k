//! Lobby player colours: YR's eight and VERA's extra colours.
//!
//! ## VERA's extra lobby colours
//!
//! gamemd's lobby lists eight colours, priorities 0..=7, and gives an observer
//! priority 8; `Game_GetLinkedColor` (`0x0069A310`) reads all nine from the
//! SessionClass table ([`crate::rules::color_scheme::PRIORITY_TO_SCHEME_INDEX`]).
//! VERA seats thirty players, so its lobbies list up to twenty-two more:
//! priorities 9..=30, each a `[Colors]` entry named by `[SkirmishColors]`.
//! gamemd has no such list, so nothing here cites a native address beyond the
//! conversion it extends. A mod's UIMD [Colors] can assign a display swatch
//! and a named scheme to each player slot without changing those priorities.
//!
//! `[SkirmishColors]` is a registry in the rules INI: `N=Name`, in order, at
//! most [`MAX_EXTRA_COLORS`] names, each a `[Colors]` entry. Without the
//! section the list is the built-in `skirmish_colors.ini`, whose `[Colors]`
//! also supplies the H,S,V of a listed name the rules `[Colors]` leaves out;
//! those entries are appended after the rules' own. A name neither defines is
//! skipped, as is `none`, a second mention of an entry, and an entry one of
//! YR's eight already shows. Rules whose `[Colors]` is too short for YR's
//! eight get no built-in colour: an appended entry would land where the
//! table points and repaint one of the eight.
//!
//! ## Dependency rules
//! - The rules projection binds UIMD names against the resolved palette.

use std::hash::Hash;
use std::sync::LazyLock;

use crate::rules::color_scheme::{
    ColorSchemeEntry, read_scheme_hsv, scheme_entry_by_name, scheme_entry_for_priority,
};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;

/// YR's lobby colours: priorities 0..=7 of the SessionClass table.
pub const RETAIL_COLOR_COUNT: usize = 8;
/// The priority gamemd gives an observer (`0x0069B97D`): the table's default.
pub const OBSERVER_PRIORITY: u8 = 8;
/// The first priority of VERA's extra lobby colours.
pub const FIRST_EXTRA_PRIORITY: u8 = OBSERVER_PRIORITY + 1;
/// Most extra colours a lobby lists: with YR's eight, one for each of thirty
/// players.
pub const MAX_EXTRA_COLORS: usize = 22;

const MAX_PLAYERS: usize = RETAIL_COLOR_COUNT + MAX_EXTRA_COLORS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct PlayerColor {
    entry: u8,
    swatch: [u8; 3],
}

const LIST_SECTION: &str = "SkirmishColors";
/// The buffer the `[Colors]` reader takes its values into (`0x00474C70`); a
/// listed name is cut the same way.
const NAME_CAPACITY: usize = 0x40;

/// `skirmish_colors.ini`: the default list and the H,S,V of its names.
fn built_in() -> &'static IniFile {
    static BUILT_IN: LazyLock<IniFile> =
        LazyLock::new(|| IniFile::from_str(include_str!("skirmish_colors.ini")));
    &BUILT_IN
}

/// The names `[SkirmishColors]` lists, in order. `None` without the section.
fn listed_names(ini: &IniFile) -> Option<Vec<String>> {
    let section = ini.section(LIST_SECTION)?;
    Some(
        section
            .keys()
            .filter_map(|key| section.read_name(key, NAME_CAPACITY))
            .map(str::to_owned)
            .collect(),
    )
}

/// The built-in `[Colors]` entry for `name`, in the built-in spelling.
fn built_in_scheme(name: &str) -> Option<ColorSchemeEntry> {
    let section = built_in().section("Colors")?;
    let key = section
        .keys()
        .find(|key| key.eq_ignore_ascii_case(name.trim()))?;
    Some(ColorSchemeEntry {
        name: key.to_string(),
        hsv: read_scheme_hsv(section, key),
    })
}

/// The player-colour conversion a rules load selects, and the colours its
/// lobby lists.
///
/// `Default` is YR's own: the eight-priority table and no extra colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SkirmishColorMode {
    /// The `[Colors]` entry of each extra lobby colour, in list order; only
    /// the first `extra_count` are set.
    #[serde(default)]
    extra_entries: [u8; MAX_EXTRA_COLORS],
    #[serde(default)]
    extra_count: u8,
    /// Presentation only. The seats, random draws and saved priorities stay
    /// identical with or without the local UI file.
    #[serde(skip)]
    player_colors: Option<[PlayerColor; MAX_PLAYERS]>,
}

// Keep the rules fingerprint about the selectable priorities. Repainting
// those priorities must not invalidate saves or change the simulation.
impl Hash for SkirmishColorMode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.extra_entries.hash(state);
        self.extra_count.hash(state);
    }
}

impl RuleSet {
    pub(crate) fn apply_player_colors(&mut self, colors: &IniSection) {
        if let Some(slots) = self
            .skirmish_color_mode
            .resolve_slots(colors, &self.color_schemes)
        {
            self.skirmish_color_mode.player_colors = Some(slots);
            self.enemy_team_palette = crate::rules::team_colors::EnemyTeamPalette::from_rules(
                self.skirmish_color_mode,
                &self.color_schemes,
            );
        }
    }
}

impl SkirmishColorMode {
    /// YR's eight-priority conversion (`PRIORITY_TO_SCHEME_INDEX`), with no
    /// extra lobby colours.
    pub const VANILLA: Self = Self {
        extra_entries: [0; MAX_EXTRA_COLORS],
        extra_count: 0,
        player_colors: None,
    };

    /// A mode whose extra lobby colours are these `[Colors]` entries.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_extra_entries(entries: &[u8]) -> Self {
        let mut mode = Self::VANILLA;
        for &entry in entries {
            mode.push_extra(entry);
        }
        mode
    }

    fn push_extra(&mut self, entry: u8) {
        self.extra_entries[usize::from(self.extra_count)] = entry;
        self.extra_count += 1;
    }

    fn extras(&self) -> &[u8] {
        &self.extra_entries[..usize::from(self.extra_count)]
    }

    /// The `[Colors]` entry of the extra lobby colour `priority` names.
    fn extra_entry(self, priority: i32) -> Option<usize> {
        let index = priority.checked_sub(i32::from(FIRST_EXTRA_PRIORITY))?;
        let entry = self.extras().get(usize::try_from(index).ok()?)?;
        Some(usize::from(*entry))
    }

    /// UIMD numbers players from one. VERA reserves priority eight for
    /// observers, so the ninth player has priority nine. Keep a malformed
    /// table from shifting later slots or offering the same scheme twice.
    fn resolve_slots(
        &self,
        colors: &IniSection,
        schemes: &[ColorSchemeEntry],
    ) -> Option<[PlayerColor; MAX_PLAYERS]> {
        let mut slots = [PlayerColor::default(); MAX_PLAYERS];
        let count = colors
            .read_int("Count", MAX_PLAYERS as i32)
            .clamp(0, MAX_PLAYERS as i32) as usize;
        let limit = self.lobby_color_count();
        let mut used = 0;
        for slot in 1..=count.min(limit) {
            let Some(name) = colors.read_name(&format!("Slot{slot}.ColorScheme"), NAME_CAPACITY)
            else {
                break;
            };
            let index = scheme_entry_by_name(schemes, name)?;
            let entry = u8::try_from(index).ok()?;
            if entry >= crate::rules::house_colors::RELATION_SELF.0
                || slots[..used].iter().any(|s| s.entry == entry)
            {
                return None;
            }
            let swatch = colors
                .read_int_fields_complete::<3>(&format!("Slot{slot}.DisplayColor"), NAME_CAPACITY)
                .filter(|rgb| rgb.iter().all(|v| (0..=255).contains(v)))
                .map(|rgb| rgb.map(|v| v as u8))
                .unwrap_or_else(|| crate::rules::color_scheme::hsv_to_rgb(schemes[index].hsv));
            slots[used] = PlayerColor { entry, swatch };
            used += 1;
        }
        if used < RETAIL_COLOR_COUNT {
            return None;
        }
        // Retain the rest of the lobby choices, skipping schemes the UI
        // already lists. Fall back to displaced base colours if necessary.
        let base = (0..RETAIL_COLOR_COUNT as i32).map(|p| scheme_entry_for_priority(p) as u8);
        for entry in self.extras().iter().copied().chain(base) {
            if used == limit {
                break;
            }
            if !slots[..used].iter().any(|s| s.entry == entry) {
                slots[used] = PlayerColor {
                    entry,
                    swatch: crate::rules::color_scheme::hsv_to_rgb(
                        schemes.get(usize::from(entry))?.hsv,
                    ),
                };
                used += 1;
            }
        }
        (used == limit).then_some(slots)
    }

    fn player_color(&self, priority: i32) -> Option<PlayerColor> {
        let slots = self.player_colors.as_ref()?;
        let index = match priority {
            0..=7 => priority,
            9..=30 => priority - 1,
            _ => return None,
        } as usize;
        (index < self.lobby_color_count()).then(|| slots[index])
    }

    pub fn display_color(&self, priority: i32) -> Option<[u8; 3]> {
        self.player_color(priority).map(|slot| slot.swatch)
    }

    /// The colour priorities a lobby lists, in order: YR's eight, then the
    /// extra colours. Priority 8 is the observer's and never listed.
    pub fn lobby_priorities(self) -> impl Iterator<Item = u8> + Clone {
        (0..RETAIL_COLOR_COUNT as u8)
            .chain((0..self.extra_count).map(|index| FIRST_EXTRA_PRIORITY + index))
    }

    pub fn lobby_color_count(self) -> usize {
        RETAIL_COLOR_COUNT + usize::from(self.extra_count)
    }

    /// Whether a lobby lists `priority` as a colour a player can hold.
    pub fn is_lobby_priority(self, priority: i32) -> bool {
        (0..RETAIL_COLOR_COUNT as i32).contains(&priority) || self.extra_entry(priority).is_some()
    }

    /// The lobby colour after `priority` in list order, wrapping; the first
    /// for a priority the lobby does not list.
    pub fn next_lobby_priority(self, priority: i32) -> u8 {
        let mut listed = self.lobby_priorities();
        listed
            .clone()
            .skip_while(|listed| i32::from(*listed) != priority)
            .nth(1)
            .or_else(|| listed.next())
            .unwrap_or(0)
    }

    /// Native `Game_GetLinkedColor` (`0x0069A310`) extended with VERA's extra
    /// lobby colours (see the module doc).
    ///
    /// Returns a scheme index, not an entry: callers divide by two
    /// ([`Self::entry_for_priority`]). An extra colour answers the odd half of
    /// its entry's pair, the half a player colour selects.
    pub fn scheme_index_for_priority(self, priority: i32) -> usize {
        if let Some(entry) = self
            .player_color(priority)
            .map(|slot| usize::from(slot.entry))
            .or_else(|| self.extra_entry(priority))
        {
            entry * 2 + 1
        } else {
            crate::rules::color_scheme::scheme_index_for_priority(priority)
        }
    }

    /// Both halves of a scheme pair refer to the same `[Colors]` entry.
    pub fn entry_for_priority(self, priority: i32) -> usize {
        self.scheme_index_for_priority(priority) / 2
    }

    /// Read the mode from one rules load. A listed name the rules `[Colors]`
    /// leaves out is appended to `schemes` from the built-in definitions, so
    /// every consumer of the scheme list sees it.
    pub fn from_ini(ini: &IniFile, schemes: &mut Vec<ColorSchemeEntry>) -> Self {
        let names = listed_names(ini)
            .or_else(|| listed_names(built_in()))
            .unwrap_or_default();
        // An extra colour that repeats one of YR's eight helps nobody tell two
        // players apart.
        let mut shown: Vec<usize> = (0..RETAIL_COLOR_COUNT as i32)
            .map(scheme_entry_for_priority)
            .collect();
        // Appending to a list too short for the eight would put a built-in
        // colour where the priority table points.
        let rules_hold_the_eight = shown.iter().all(|&entry| entry < schemes.len());
        let mut mode = Self::VANILLA;
        for name in names {
            if name.eq_ignore_ascii_case("none") || name.eq_ignore_ascii_case("<none>") {
                continue;
            }
            if usize::from(mode.extra_count) == MAX_EXTRA_COLORS {
                log::warn!(
                    "[{LIST_SECTION}] lists more than {MAX_EXTRA_COLORS} colours; {name} and later are ignored"
                );
                break;
            }
            let known = scheme_entry_by_name(schemes, &name);
            let entry = known.unwrap_or(schemes.len());
            // A house colour is a byte, and its top value means "no remap".
            let Some(entry_byte) = u8::try_from(entry)
                .ok()
                .filter(|&entry| entry != crate::rules::house_colors::NO_REMAP.0)
            else {
                log::warn!(
                    "[{LIST_SECTION}] {name}: [Colors] entry {entry} is past the last house colour"
                );
                continue;
            };
            if known.is_none() {
                let Some(scheme) = built_in_scheme(&name).filter(|_| rules_hold_the_eight) else {
                    log::warn!("[{LIST_SECTION}] names {name}, but [Colors] has no such entry");
                    continue;
                };
                schemes.push(scheme);
            }
            if shown.contains(&entry) {
                continue;
            }
            shown.push(entry);
            mode.push_extra(entry_byte);
        }
        mode
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    /// The retail `[Colors]` entries YR's eight priorities select.
    const RETAIL_EIGHT: [usize; 8] = [1, 5, 10, 14, 6, 12, 8, 7];

    #[test]
    fn ui_player_slots_pair_the_display_color_with_the_named_scheme() {
        let mut text = String::from("[Colors]\n");
        for index in 0..15 {
            text.push_str(&format!("Shade{index}={index},200,200\n"));
        }
        let ini = IniFile::from_str(&text);
        let mut schemes = crate::rules::color_scheme::parse_color_schemes(&ini);
        let mut mode = SkirmishColorMode::from_ini(&ini, &mut schemes);
        let original = mode;
        let mut ui = String::from("[Colors]\nCount=10\nSlot3.DisplayColor=15,205,17\n");
        for slot in 1..=9 {
            ui.push_str(&format!("Slot{slot}.ColorScheme=shade{}\n", 15 - slot));
        }
        let read = |text: &str| {
            let ui = IniFile::from_str(text);
            original.resolve_slots(ui.section("Colors").unwrap(), &schemes)
        };
        mode.player_colors = read(&ui);
        assert_eq!(original.display_color(0), None);
        assert_eq!(
            mode.display_color(0),
            Some(crate::rules::color_scheme::hsv_to_rgb(schemes[14].hsv))
        );
        assert_eq!(mode.display_color(2), Some([15, 205, 17]));
        assert_eq!(mode.entry_for_priority(2), 12);
        assert_eq!(mode.scheme_index_for_priority(2), 25);
        assert_eq!(mode.entry_for_priority(9), 6);
        assert_eq!(mode.entry_for_priority(8), original.entry_for_priority(8));
        assert_eq!(mode.display_color(8), None);
        assert_eq!(mode.display_color(-2), None);
        assert_eq!(mode.lobby_color_count(), original.lobby_color_count());
        let entries: std::collections::BTreeSet<_> = mode
            .lobby_priorities()
            .map(|p| mode.entry_for_priority(i32::from(p)))
            .collect();
        assert_eq!(entries.len(), mode.lobby_color_count());
        assert!(read(&ui.replace("Count=10", "Count=7")).is_none());
        assert!(read(&ui.replace("Count=10", "Count=8")).is_some());
        assert!(read(&ui.replace("shade12", "missing")).is_none());
        assert!(read(&ui.replace("shade12", "shade14")).is_none());
        let malformed = read(&ui.replace("15,205,17", "256,3")).unwrap();
        assert_eq!(
            malformed[2].swatch,
            crate::rules::color_scheme::hsv_to_rgb(schemes[12].hsv)
        );
    }

    #[test]
    fn retail_rules_list_thirty_colours_none_black_white_or_grey() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let mode = rules.skirmish_colors();
        let listed: Vec<u8> = mode.lobby_priorities().collect();
        assert_eq!(listed.len(), 30);
        assert_eq!(listed[..8], [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(listed[8..], (9..=30).collect::<Vec<u8>>()[..]);
        assert!(!mode.is_lobby_priority(i32::from(OBSERVER_PRIORITY)));

        // YR's eight keep their entries; the extras follow the rules' own
        // [Colors] in list order, the first of them VeraBurgundy.
        let entries: Vec<usize> = listed
            .iter()
            .map(|&priority| mode.entry_for_priority(i32::from(priority)))
            .collect();
        assert_eq!(entries[..8], RETAIL_EIGHT);
        let first_extra = rules.color_schemes.len() - 22;
        assert_eq!(
            entries[8..],
            (first_extra..first_extra + 22).collect::<Vec<_>>()[..]
        );
        assert_eq!(rules.color_schemes[first_extra].name, "VeraBurgundy");
        assert_eq!(mode.scheme_index_for_priority(9), first_extra * 2 + 1);

        // Every listed colour has a hue a player can name: neither washed out
        // nor dark, and no two share an entry.
        for (index, &entry) in entries.iter().enumerate() {
            let scheme = &rules.color_schemes[entry];
            let [_, saturation, value] = scheme.hsv;
            assert!(
                saturation >= 100 && value >= 100,
                "{}: {:?}",
                scheme.name,
                scheme.hsv
            );
            assert!(
                !entries[..index].contains(&entry),
                "{} listed twice",
                scheme.name
            );
        }

        // 8 stays the observer's default and a priority past the list keeps
        // the native pass-through.
        assert_eq!(mode.entry_for_priority(8), 2);
        assert_eq!(mode.scheme_index_for_priority(31), 31);
    }

    #[test]
    fn a_rules_list_replaces_the_built_in_one_and_skips_what_it_cannot_show() {
        let mut text = String::from("[Colors]\n");
        for index in 0..15 {
            text.push_str(&format!("Stock{index}={index},200,200\n"));
        }
        // Mine is the rules' own entry 15; VeraTeal is a built-in name the
        // rules redefine as entry 16; VeraLime comes from the built-in file.
        text.push_str(
            "Mine=10,20,30\nVeraTeal=1,2,3\n\
             [SkirmishColors]\n1=Mine\n2=none\n3=NoSuchColour\n4=veralime\n\
             5=Stock5\n6=MINE\n7=VeraTeal\n",
        );
        let ini = IniFile::from_str(&text);
        let mut schemes = crate::rules::color_scheme::parse_color_schemes(&ini);
        let mode = SkirmishColorMode::from_ini(&ini, &mut schemes);

        // `none` and the unknown name are skipped, Stock5 is YR's red, and the
        // second Mine repeats the first.
        assert_eq!(
            mode.lobby_priorities().collect::<Vec<_>>()[8..],
            [9, 10, 11]
        );
        assert_eq!(mode.entry_for_priority(9), 15);
        assert_eq!(mode.entry_for_priority(10), 17);
        assert_eq!(mode.entry_for_priority(11), 16);
        assert_eq!(schemes.len(), 18);
        assert_eq!(schemes[17].name, "VeraLime");
        assert_eq!(schemes[17].hsv, [54, 255, 235]);
        assert_eq!(schemes[16].hsv, [1, 2, 3]);
        // Past the list, the native tail still answers.
        assert_eq!(mode.entry_for_priority(12), 6);

        assert_eq!(mode.next_lobby_priority(7), 9);
        assert_eq!(mode.next_lobby_priority(11), 0);
        assert_eq!(mode.next_lobby_priority(8), 0);
    }
}
