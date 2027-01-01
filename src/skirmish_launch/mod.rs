//! App-level skirmish launch contract.
//!
//! This module is intentionally data-only: it packages the lobby state the app
//! needs to create stock-offline houses and initial spawns without making `sim/`
//! depend on UI, rendering, audio, or networking modules.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::rules::personal_rules::PersonalRules;
use crate::rules::skirmish_colors::SkirmishColorMode;
use crate::sim::game_options::{GameOptions, RoomBans};
use crate::sim::rng::SimRng;
use crate::skirmish_modes::SkirmishGameMode;

// The mode every fixed developer and capture launch selects, the skirmish
// modes' own.
pub use crate::skirmish_modes::BATTLE_MODE_ID;
pub const SKIRMISH_PLAYER_SLOT_COUNT: usize = 8;
pub const SKIRMISH_AI_SLOT_COUNT: usize = SKIRMISH_PLAYER_SLOT_COUNT - 1;
/// VERA seats up to thirty players in a network room: its rooms page their
/// roster, and its lobbies list a colour for each
/// ([`crate::rules::skirmish_colors`]).
pub use vera20k_values::values::NETWORK_PLAYER_SLOT_COUNT;
// The most player rows a Skirmish map may seat. The rules own it: their House
// selectors (`<Player @ A>` and on) count one per row.
pub use crate::rules::native_processing::SKIRMISH_MAX_SLOT_COUNT;
/// Neutral and Special — the two non-player Houses native always constructs.
pub const SKIRMISH_NEUTRAL_HOUSE_COUNT: usize = 2;
/// Slots reserved for mods/future use. They exist in the 128-wide House space
/// but no Skirmish row or selector may claim them.
pub const SKIRMISH_RESERVED_HOUSE_COUNT: usize = 6;
/// Every addressable House slot. Fills the `i8` positive half and the 128-bit
/// reservation word exactly; the compile-time checks below keep that true.
pub const SKIRMISH_HOUSE_SLOT_COUNT: usize = 128;
const _: () = assert!(
    SKIRMISH_MAX_SLOT_COUNT + SKIRMISH_NEUTRAL_HOUSE_COUNT + SKIRMISH_RESERVED_HOUSE_COUNT
        == SKIRMISH_HOUSE_SLOT_COUNT
);
const _: () = assert!(SKIRMISH_HOUSE_SLOT_COUNT == i8::MAX as usize + 1);
const _: () = assert!(SKIRMISH_HOUSE_SLOT_COUNT == u128::BITS as usize);
/// YR's eight lobby colours, priorities 0..=7. The colours a lobby lists
/// beyond them are [`SkirmishColorMode::lobby_priorities`].
pub const HOUSE_COLOR_COUNT: usize = crate::rules::skirmish_colors::RETAIL_COLOR_COUNT;

/// One human node in the native pre-Fill House-construction roster.
///
/// Nodes are stably sorted by the signed color DWORD (CreateHouses687F66..84). Observers still
/// construct a House (and therefore consume the constructor timer draw), but
/// do not increase Gather's required-start count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillHumanHouse {
    pub priority: i32,
    pub source_order: u8,
    pub observer: bool,
}

/// One native AI session slot before active opponents are compacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillAiHouseSlot {
    pub slot_index: u8,
    pub valid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum PreFillFixedHouse {
    Neutral,
    Special,
}

/// Immutable House roster consumed identically by both noncampaign pre-Fill
/// construction passes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillHouseRoster {
    human_nodes: Vec<PreFillHumanHouse>,
    ai_slots: Vec<PreFillAiHouseSlot>,
    fixed_tail: [PreFillFixedHouse; 2],
}

impl PreFillHouseRoster {
    pub fn new(
        mut human_nodes: Vec<PreFillHumanHouse>,
        mut ai_slots: Vec<PreFillAiHouseSlot>,
    ) -> Self {
        // Native sorts by the signed color DWORD and preserves source-list
        // order for ties. `source_order` makes that ordering independent of
        // whichever app adapter assembled this normalized value.
        human_nodes.sort_by_key(|node| (node.priority, node.source_order));
        ai_slots.sort_by_key(|slot| slot.slot_index);
        Self {
            human_nodes,
            ai_slots,
            fixed_tail: [PreFillFixedHouse::Neutral, PreFillFixedHouse::Special],
        }
    }

    /// Historical one-human, eight-row setup for captured launch fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_compact_skirmish(active_ai_count: usize) -> Self {
        let ai_slots = (0..SKIRMISH_PLAYER_SLOT_COUNT)
            .map(|slot_index| PreFillAiHouseSlot {
                slot_index: slot_index as u8,
                valid: slot_index > 0 && slot_index <= active_ai_count,
            })
            .collect();
        Self::new(
            vec![PreFillHumanHouse {
                priority: 0,
                source_order: 0,
                observer: false,
            }],
            ai_slots,
        )
    }

    pub fn human_nodes(&self) -> &[PreFillHumanHouse] {
        &self.human_nodes
    }

    pub fn ai_slots(&self) -> &[PreFillAiHouseSlot] {
        &self.ai_slots
    }

    pub fn fixed_tail(&self) -> &[PreFillFixedHouse; 2] {
        &self.fixed_tail
    }

    pub fn created_house_count(&self) -> usize {
        self.human_nodes.len()
            + self.ai_slots.iter().filter(|slot| slot.valid).count()
            + self.fixed_tail.len()
    }

    pub fn nonobserver_house_count(&self) -> usize {
        self.nonobserver_human_count() + self.ai_slots.iter().filter(|slot| slot.valid).count()
    }

    /// Gather688415..42F adds the declared AI count even if Cooperative
    /// changed that count while leaving its constructor rows alone.
    pub fn required_start_count(&self, declared_ai: i32) -> usize {
        (self.nonobserver_human_count() as i32)
            .wrapping_add(declared_ai)
            .max(0) as usize
    }

    pub fn nonobserver_human_count(&self) -> usize {
        self.human_nodes
            .iter()
            .filter(|node| !node.observer)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "SkirmishLaunchModeInput")]
pub struct SkirmishLaunchMode {
    pub class: crate::skirmish_modes::MpModeClass,
    pub id: i32,
    pub ui_name_key: String,
    pub tooltip_key: String,
    pub override_file: String,
    pub map_filter: String,
    pub random_maps_allowed: bool,
    pub allies_allowed: bool,
    pub must_ally: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishLaunchModeInput {
    #[serde(default)]
    class: Option<crate::skirmish_modes::MpModeClass>,
    id: i32,
    ui_name_key: String,
    tooltip_key: String,
    override_file: String,
    map_filter: String,
    random_maps_allowed: bool,
    allies_allowed: bool,
    must_ally: bool,
}

impl TryFrom<SkirmishLaunchModeInput> for SkirmishLaunchMode {
    type Error = String;
    fn try_from(input: SkirmishLaunchModeInput) -> Result<Self, Self::Error> {
        // Compatibility only: original MPModesMD catalog identities read by5D7CE0.
        // Production catalog conversion always supplies class explicitly.
        let class = input
            .class
            .or_else(|| {
                Self::stock(input.id)
                    .filter(|stock| {
                        stock
                            .override_file
                            .eq_ignore_ascii_case(&input.override_file)
                    })
                    .map(|stock| stock.class)
            })
            .ok_or_else(|| "legacy custom launch mode requires an explicit class".to_owned())?;
        Ok(Self {
            class,
            id: input.id,
            ui_name_key: input.ui_name_key,
            tooltip_key: input.tooltip_key,
            override_file: input.override_file,
            map_filter: input.map_filter,
            random_maps_allowed: input.random_maps_allowed,
            allies_allowed: input.allies_allowed,
            must_ally: input.must_ally,
        })
    }
}

impl SkirmishLaunchMode {
    /// The lobby selects a rules package by mode number, class and override INI.
    pub fn same_rules_entry(&self, other: &Self) -> bool {
        self.id == other.id
            && self.class == other.class
            && self
                .override_file
                .eq_ignore_ascii_case(&other.override_file)
    }

    pub fn apply_official_settings(&mut self, published: &Self) {
        self.allies_allowed = published.allies_allowed;
        self.must_ally = published.must_ally;
        self.map_filter.clone_from(&published.map_filter);
        self.random_maps_allowed = published.random_maps_allowed;
    }

    pub fn from_game_mode(mode: &SkirmishGameMode) -> Self {
        Self {
            class: mode.class,
            id: mode.id,
            ui_name_key: mode.ui_name_key.clone(),
            tooltip_key: mode.tooltip_key.clone(),
            override_file: mode.override_file.clone(),
            map_filter: mode.map_filter.clone(),
            random_maps_allowed: mode.random_maps_allowed,
            allies_allowed: mode.allies_allowed,
            must_ally: mode.must_ally,
        }
    }

    /// Stock YR `MPModesMD.ini` row `id` after its override INI, the one
    /// versioned copy of the retail rows. Fixed launches (headless, external
    /// spawn) take their row here. A test pins every row to the retail
    /// roster.
    pub fn stock(id: i32) -> Option<Self> {
        use crate::skirmish_modes::MpModeClass::{
            Battle, Cooperative, FreeForAll, ManBattle, Unholy,
        };
        #[rustfmt::skip]
        let (class, name, override_file, map_filter, random_maps, allies, must_ally) = match id {
            1 => (Battle, "Battle", "MPBattleMD.ini", "standard", true, true, false),
            2 => (FreeForAll, "FreeForAll", "MPFreeForAllMD.ini", "standard", true, false, false),
            3 => (Cooperative, "Cooperative", "MPCoopMD.ini", "cooperative", false, false, false),
            4 => (Unholy, "UnholyAlliance", "MPUnholyMD.ini", "standard", false, true, false),
            5 => (ManBattle, "Megawealth", "MPMWMD.ini", "megawealth", false, true, false),
            6 => (ManBattle, "Duel", "MPDuelMD.ini", "duel", false, true, false),
            7 => (ManBattle, "MeatGrind", "MPMeatMD.ini", "meatgrind", false, true, false),
            8 => (ManBattle, "NavalWar", "MPNavalMD.ini", "navalwar", false, true, false),
            9 => (Battle, "TeamGame", "MPTeamMD.ini", "teamgame", false, true, true),
            _ => return None,
        };
        Some(Self {
            class,
            id,
            ui_name_key: format!("GUI:{name}"),
            tooltip_key: format!("STT:Mode{name}"),
            override_file: override_file.to_owned(),
            map_filter: map_filter.to_owned(),
            random_maps_allowed: random_maps,
            allies_allowed: allies,
            must_ally,
        })
    }

    /// Stock classic Red Alert 2 `MPModes.ini` row `id` after its override INI.
    pub fn stock_ra2(id: i32) -> Option<Self> {
        use crate::skirmish_modes::MpModeClass::{
            Battle, Cooperative, FreeForAll, ManBattle, Unholy,
        };
        #[rustfmt::skip]
        let (class, name, override_file, map_filter, random_maps, allies, must_ally) = match id {
            1 => (Battle, "Battle", "MPBattle.ini", "standard", true, true, false),
            2 => (FreeForAll, "FreeForAll", "MPFreeForAll.ini", "standard", true, true, false),
            3 => (Cooperative, "Cooperative", "MPCoop.ini", "cooperative", false, false, false),
            4 => (Unholy, "UnholyAlliance", "MPUnholy.ini", "standard", false, true, false),
            5 => (ManBattle, "Megawealth", "MPMW.ini", "megawealth", false, true, false),
            6 => (ManBattle, "Duel", "MPDuel.ini", "duel", false, true, false),
            7 => (ManBattle, "MeatGrind", "MPMeat.ini", "meatgrind", false, true, false),
            8 => (ManBattle, "NavalWar", "MPNaval.ini", "navalwar", false, true, false),
            _ => return None,
        };
        Some(Self {
            class,
            id,
            ui_name_key: format!("GUI:{name}"),
            tooltip_key: format!("STT:Mode{name}"),
            override_file: override_file.to_owned(),
            map_filter: map_filter.to_owned(),
            random_maps_allowed: random_maps,
            allies_allowed: allies,
            must_ally,
        })
    }

    /// The stock row of this id when every consumed field matches it, keys
    /// and file names compared ASCII case-insensitively. The class is not
    /// compared; the stock row supplies it.
    pub fn matching_stock(&self) -> Option<Self> {
        Self::stock(self.id).filter(|stock| {
            self.ui_name_key.eq_ignore_ascii_case(&stock.ui_name_key)
                && self.tooltip_key.eq_ignore_ascii_case(&stock.tooltip_key)
                && self
                    .override_file
                    .eq_ignore_ascii_case(&stock.override_file)
                && self.map_filter.eq_ignore_ascii_case(&stock.map_filter)
                && self.random_maps_allowed == stock.random_maps_allowed
                && self.allies_allowed == stock.allies_allowed
                && self.must_ally == stock.must_ally
        })
    }
}

/// Stable native HouseType array identity. Stock menu names are compatibility
/// constants; accepted settings may reference any allocated Country entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "LaunchCountryInput", into = "u16")]
pub struct LaunchCountry(crate::rules::ruleset::CountryIdx);

#[derive(Deserialize)]
#[serde(untagged)]
enum LaunchCountryInput {
    Index(u16),
    Legacy(String),
}

impl TryFrom<LaunchCountryInput> for LaunchCountry {
    type Error = String;
    fn try_from(input: LaunchCountryInput) -> Result<Self, Self::Error> {
        match input {
            LaunchCountryInput::Index(index) => Ok(Self(crate::rules::ruleset::CountryIdx(index))),
            LaunchCountryInput::Legacy(name) => {
                let names = [
                    "America",
                    "Korea",
                    "France",
                    "Germany",
                    "GreatBritain",
                    "Libya",
                    "Iraq",
                    "Cuba",
                    "Russia",
                    "Yuri",
                ];
                names
                    .iter()
                    .position(|candidate| *candidate == name)
                    .map(|index| Self::from_country_index(index as u32))
                    .ok_or_else(|| format!("unknown legacy launch country {name}"))
            }
        }
    }
}

impl Default for LaunchCountry {
    fn default() -> Self {
        Self::America
    }
}

impl From<LaunchCountry> for u16 {
    fn from(country: LaunchCountry) -> Self {
        country.raw_index()
    }
}

#[expect(
    non_upper_case_globals,
    reason = "preserve existing named launch constants and legacy profiles"
)]
impl LaunchCountry {
    pub const America: Self = Self(crate::rules::ruleset::CountryIdx(0));
    pub const Korea: Self = Self(crate::rules::ruleset::CountryIdx(1));
    pub const France: Self = Self(crate::rules::ruleset::CountryIdx(2));
    pub const Germany: Self = Self(crate::rules::ruleset::CountryIdx(3));
    pub const GreatBritain: Self = Self(crate::rules::ruleset::CountryIdx(4));
    pub const Libya: Self = Self(crate::rules::ruleset::CountryIdx(5));
    pub const Iraq: Self = Self(crate::rules::ruleset::CountryIdx(6));
    pub const Cuba: Self = Self(crate::rules::ruleset::CountryIdx(7));
    pub const Russia: Self = Self(crate::rules::ruleset::CountryIdx(8));
    pub const Yuri: Self = Self(crate::rules::ruleset::CountryIdx(9));
    /// The stock ten-player menu domain, not the allocated registry's bounds.
    pub const ALL: [Self; 10] = [
        Self::America,
        Self::Korea,
        Self::France,
        Self::Germany,
        Self::GreatBritain,
        Self::Libya,
        Self::Iraq,
        Self::Cuba,
        Self::Russia,
        Self::Yuri,
    ];

    pub const fn index(self) -> crate::rules::ruleset::CountryIdx {
        self.0
    }
    pub const fn raw_index(self) -> u16 {
        self.0.0
    }
    /// Draw a playable stock country in the active edition.
    pub fn draw_stock(rng: &mut SimRng) -> Self {
        // YR's gamemd draws Random(0, 9) for AI and human Random rows
        // (0x0069B670, 0x0069B760). RA2's game.exe redraws
        // Random(0, countries - 1) until the country is Multiplay and not
        // MultiplayPassive (0x00672940, 0x00672A30). Retail rules.ini lists 13
        // countries, only 0..=8 playable (9 is passive GDI), and Random(0, 12)
        // and Random(0, 8) use the same 4-bit mask, so one (0, 8) draw takes
        // the same draws and gives the same country. RESIDUAL: an RA2 rules.ini
        // that changes which countries are playable still draws 0..=8.
        let last = if crate::util::ra2_launch::enabled() {
            Self::Russia
        } else {
            Self::Yuri
        };
        Self::from_country_index(rng.next_range_u32_inclusive(0, u32::from(last.raw_index())))
    }

    pub fn from_country_index(index: u32) -> Self {
        Self(crate::rules::ruleset::CountryIdx(
            u16::try_from(index).expect("Country index exceeds canonical registry identity space"),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum LaunchStartPosition {
    /// No start reserved; the launch assigns one (the shell's Random entry).
    Auto,
    /// Specific waypoint index.
    Position(u8),
}

impl LaunchStartPosition {
    /// The shell's start item data: -2 for Auto (the Random entry), else the
    /// waypoint.
    pub const fn shell_value(self) -> i32 {
        match self {
            Self::Auto => -2,
            Self::Position(index) => index as i32,
        }
    }

    /// Reads the shell's start item data: -2 or -1 as Auto, and 0..=119 as a
    /// waypoint index below [`SKIRMISH_MAX_SLOT_COUNT`], the shell's own
    /// start list. Any other value is outside the domain and is refused.
    pub fn from_shell_value(value: i32) -> Option<Self> {
        match value {
            -2 | -1 => Some(Self::Auto),
            _ => u8::try_from(value)
                .ok()
                .filter(|&index| usize::from(index) < SKIRMISH_MAX_SLOT_COUNT)
                .map(Self::Position),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum LaunchTeam {
    None,
    Team(u8),
}

impl LaunchTeam {
    /// Reads the shell's team item data: -2 or -1 as no team, and 0..=255 as
    /// a team index. Any other value is outside the domain and is refused.
    pub fn from_shell_value(value: i32) -> Option<Self> {
        match value {
            -2 | -1 => Some(Self::None),
            _ => u8::try_from(value).ok().map(Self::Team),
        }
    }
    /// The shell's team item data: -2 for no team.
    pub const fn shell_value(self) -> i32 {
        match self {
            Self::None => -2,
            Self::Team(index) => index as i32,
        }
    }
}

/// A side or colour pick as shell item data: -2 for Random, else its index.
const fn pick_shell_value(random: bool, index: i32) -> i32 {
    if random { -2 } else { index }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub enum AiDifficulty {
    #[default]
    Easy,
    Normal,
    /// Westwood Brutal, using the match's original Hard rules.
    Hard,
    /// Adaptive VERA commander. Its native difficulty index remains Hard.
    Vera,
}

impl AiDifficulty {
    /// Room and launcher identifiers. Keep the three original codes stable.
    pub const fn seat_code(self) -> i32 {
        match self {
            Self::Vera => 3,
            _ => self.as_i32(),
        }
    }

    pub const fn from_seat_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Hard),
            1 => Some(Self::Normal),
            2 => Some(Self::Easy),
            3 => Some(Self::Vera),
            _ => None,
        }
    }

    /// The native difficulty tables still have only three entries.
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Hard | Self::Vera => 0,
            Self::Normal => 1,
            Self::Easy => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishLaunchOptions {
    pub starting_credits: i32,
    pub unit_count: i32,
    pub tech_level: i32,
    pub game_speed: i32,
    /// Rules-owned default/global difficulty retained from
    /// `[MultiplayerDialogSettings]`. Offline AI houses carry their selected
    /// row difficulty separately; this value is not their shared authority.
    pub default_ai_difficulty: i32,
    pub short_game: bool,
    pub bases: bool,
    pub bridges_destroyable: bool,
    pub super_weapons: bool,
    pub build_off_ally: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,
    pub fog_of_war: bool,
    pub shroud: bool,
    pub tiberium_grows: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,
    /// VERA's No Harvester Auto-Attack ([`GameOptions::no_harvester_auto_attack`]).
    /// Left out while off, so a room without it sends the options it sent
    /// before the option; a game or lobby from before it cannot read options
    /// that carry it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_harvester_auto_attack: bool,
    /// VERA's Upgrade Crate Limit ([`GameOptions::upgrade_crate_limit`]), 0
    /// for gamemd's own. Left out at 0, so a room without it sends the
    /// options it sent before the option.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub upgrade_crate_limit: u16,
    /// VERA's Extra Upgrade Crates ([`GameOptions::extra_upgrade_crates`]).
    /// Left out while off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extra_upgrade_crates: bool,
    /// VERA's Computer Takeover ([`GameOptions::computer_takeover`]). Left
    /// out while off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computer_takeover: bool,
    pub ally_change_allowed: bool,
    /// VERA's room bans. Left out when empty, so a room without bans sends
    /// the same options as before them.
    #[serde(default, skip_serializing_if = "RoomBans::is_empty")]
    pub bans: RoomBans,
    /// VERA's room Teams setting: how many teams the room seats its players
    /// on ([`ROOM_TEAMS`]), or `None` for Off. The match reads it only to
    /// start players who share bases together ([`SkirmishLaunchSession::shares_bases`]).
    /// Left out while Off, as the bans are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams: Option<u8>,
    /// Balance automatically, which hosts on 0.3.2 to 0.3.4 send with Teams.
    /// Read only so that their options parse; nothing reads it, and it is
    /// never sent.
    #[serde(default, skip_serializing)]
    pub auto_balance: bool,
    /// VERA's room join queue: the spectators who asked to play while no
    /// seat was free, by name, first first. The host's game seats the first
    /// when a seat frees. Only the room reads it. Left out while nobody
    /// waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<String>,
    /// VERA's room rules: the host's Options switches ([`HostRules`]). Left
    /// out while all are off.
    #[serde(default, skip_serializing_if = "HostRules::is_empty")]
    pub host_rules: HostRules,
    /// VERA's per-seat starting credits: the seats the host gave their own
    /// amount in place of [`Self::starting_credits`] ([`SeatCredits`]),
    /// written only through [`Self::set_seat_credits`]. Left out while
    /// empty, so a room without them sends the options it sent before them.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "seat_credits_input"
    )]
    pub seat_credits: Vec<SeatCredits>,
}

/// The most a seat may start with ([`SeatCredits`]).
pub const MAX_SEAT_CREDITS: i32 = 1_000_000;

/// VERA: one seat's starting credits, set by a room's host for a handicap
/// or a bid. `row` is the seat's `raw_slot_index` and `player` the person
/// on it, `None` for an AI. The House built for that seat starts with
/// `credits` in place of the room's Credits while the same player (or an AI)
/// sits there; anyone else seated there later gets the room's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SeatCredits {
    pub row: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    pub credits: i32,
}

/// The longest player name a seat's credits keep, in bytes.
const MAX_SEAT_PLAYER_NAME: usize = 64;

/// Seat credits a launch admits: rows inside the Skirmish rows, each once,
/// in row order, with `0..=MAX_SEAT_CREDITS` credits.
pub fn checked_seat_credits(mut seats: Vec<SeatCredits>) -> Result<Vec<SeatCredits>, String> {
    seats.sort_by_key(|seat| seat.row);
    if seats
        .iter()
        .any(|seat| usize::from(seat.row) >= SKIRMISH_MAX_SLOT_COUNT)
        || seats.windows(2).any(|pair| pair[0].row == pair[1].row)
    {
        return Err("seat credits need distinct rows inside the Skirmish rows".into());
    }
    if seats.iter().any(|seat| {
        seat.player
            .as_ref()
            .is_some_and(|name| name.is_empty() || name.len() > MAX_SEAT_PLAYER_NAME)
    }) {
        return Err("seat credits name a player of 1 to 64 bytes".into());
    }
    if seats
        .iter()
        .any(|seat| !(0..=MAX_SEAT_CREDITS).contains(&seat.credits))
    {
        return Err(format!("seat credits must be 0..={MAX_SEAT_CREDITS}"));
    }
    Ok(seats)
}

/// Deserializes [`SkirmishLaunchOptions::seat_credits`] ([`checked_seat_credits`]).
pub fn seat_credits_input<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<SeatCredits>, D::Error> {
    checked_seat_credits(Vec::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

/// VERA: the rules a network room plays besides its options, which only its
/// host sets: the host's Terrain Deformation box, Superweapon Limit, Building
/// Production Queue and Fix Original Gameplay Bugs box.
/// Every player's match plays these instead of their own, except in a co-op
/// campaign (`MatchSession::network_personal_rules`); offline games play the
/// player's own (`ProcessAssets::use_personal_rules`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostRules {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terrain_deformation: bool,
    /// The Superweapon Limit, 0 while off. Left out while off, so a room
    /// without it sends the rules it sent before the setting; a guest plays
    /// another value as [`admitted_superweapon_limit`] reads it.
    ///
    /// [`admitted_superweapon_limit`]: crate::rules::personal_rules::admitted_superweapon_limit
    #[serde(default, skip_serializing_if = "is_zero")]
    pub superweapon_limit: u8,
    /// The Building Production Queue. Left out while off, so a room without
    /// it sends the rules it sent before the setting; a lobby or LAN guest
    /// from before it cannot read options that carry it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub building_production_queue: bool,
    /// The Fix Original Gameplay Bugs box (docs/en/original-bug-fixes.md).
    /// Left out while off, so a room without it sends the rules it sent
    /// before the setting; a lobby or LAN guest from before it cannot read
    /// options that carry it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fix_original_bugs: bool,
    /// Optional Unit Rebalance rules overlay. Left out while off, so a room
    /// without it sends the exact rules it sent before the setting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unit_rebalance: bool,
    /// The room's Dropships box (docs/en/dropship-loadout.md): every player
    /// buys units before the battle. Left out while off, so a room without
    /// it sends the rules it sent before the setting; a lobby or LAN guest
    /// from before it cannot read options that carry it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropship_loadout: bool,
    /// The room host can opt into original movement for this match.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retail_pathfinding: bool,
    /// The host's `[VERA] WasmBudget=`, 0 while unset. Left out while unset.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub wasm_budget: u32,
    /// The host's room switch "Allow automation" (Wasm client modules,
    /// RFC 0001 6i). Left out while off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automation_allowed: bool,
    /// The host's VERARULES.INI in base64, which games sent until the file
    /// was retired for mods of the player's own. Never sent now; read only so
    /// that a room or a replay from such a game is refused by
    /// [`Self::personal_rules`] with a reason rather than unread.
    #[serde(rename = "personal_rules", default, skip_serializing)]
    pub retired_personal_rules: Option<String>,
    /// The host's Crate Maximum (`[CrateRules] CrateMaximum=`), absent while
    /// the scenario's own rules stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crate_maximum: Option<i32>,
    /// The host's Crate Minimum (`[CrateRules] CrateMinimum=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crate_minimum: Option<i32>,
    /// The host's Crate Regen in average minutes (`[CrateRules] CrateRegen=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crate_regen_minutes: Option<i32>,
    /// The host's Tiberium Value percentage, scaling each `[Tiberiums]` type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiberium_value_percent: Option<u16>,
    /// The host's Tiberium Growth/Spread speed percentage (0 disables both).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiberium_growth_percent: Option<u16>,
}

impl HostRules {
    pub fn is_empty(&self) -> bool {
        !self.terrain_deformation
            && self.superweapon_limit == 0
            && !self.building_production_queue
            && !self.fix_original_bugs
            && !self.unit_rebalance
            && !self.dropship_loadout
            && !self.retail_pathfinding
            && self.wasm_budget == 0
            && !self.automation_allowed
            && !self.has_economy_overrides()
    }

    pub fn has_economy_overrides(&self) -> bool {
        self.crate_maximum.is_some()
            || self.crate_minimum.is_some()
            || self.crate_regen_minutes.is_some()
            || self.tiberium_value_percent.is_some()
            || self.tiberium_growth_percent.is_some()
    }

    /// Keep all older room rules when the lobby cannot share the economy settings.
    pub fn clear_economy_overrides(&mut self) {
        self.crate_maximum = None;
        self.crate_minimum = None;
        self.crate_regen_minutes = None;
        self.tiberium_value_percent = None;
        self.tiberium_growth_percent = None;
    }

    /// The host's own rules as its room shares them: its Terrain Deformation
    /// box, Superweapon Limit, Building Production Queue and Fix Original
    /// Gameplay Bugs box. The Game Options' Superweapons page stays the
    /// player's own: the lobby takes only the room rules it knows, so a room
    /// plays the Superweapon Limit alone.
    pub fn from_own(own: &PersonalRules) -> Self {
        Self {
            terrain_deformation: own.terrain_deformation(),
            superweapon_limit: own.superweapon_limit(),
            building_production_queue: own.building_production_queue(),
            fix_original_bugs: own.fix_original_bugs(),
            unit_rebalance: own.unit_rebalance(),
            // The host's skirmish choice never carries into a room: it makes
            // an online game unranked, so the host ticks it there.
            dropship_loadout: false,
            // Every room starts on VERA20K, independent of the host's
            // last skirmish. Retail makes an online game unranked.
            retail_pathfinding: false,
            wasm_budget: own.wasm_budget(),
            automation_allowed: own.automation_allowed(),
            retired_personal_rules: None,
            crate_maximum: own.crate_maximum(),
            crate_minimum: own.crate_minimum(),
            crate_regen_minutes: own.crate_regen_minutes(),
            tiberium_value_percent: own.tiberium_value_percent(),
            tiberium_growth_percent: own.tiberium_growth_percent(),
        }
    }

    /// The rules every player's match plays. Another game sent them, so a
    /// room from a game that still shares VERARULES.INI is refused.
    pub fn personal_rules(&self) -> Result<PersonalRules, String> {
        if self.retired_personal_rules.is_some() {
            return Err("the host shares VERARULES.INI, which this version no longer plays".into());
        }
        let mut rules = PersonalRules::for_room(self.retail_pathfinding);
        rules.set_terrain_deformation(self.terrain_deformation);
        rules.set_superweapon_limit(i32::from(self.superweapon_limit));
        rules.set_building_production_queue(self.building_production_queue);
        rules.set_fix_original_bugs(self.fix_original_bugs);
        rules.set_unit_rebalance(self.unit_rebalance);
        rules.set_dropship_loadout(self.dropship_loadout);
        rules.set_wasm_budget(self.wasm_budget);
        rules.set_automation_allowed(self.automation_allowed);
        if let Some(max) = self.crate_maximum {
            rules.set_crate_maximum(max);
        }
        if let Some(min) = self.crate_minimum {
            rules.set_crate_minimum(min);
        }
        if let Some(regen) = self.crate_regen_minutes {
            rules.set_crate_regen_minutes(regen);
        }
        if let Some(percent) = self.tiberium_value_percent {
            rules.set_tiberium_value_percent(percent);
        }
        if let Some(percent) = self.tiberium_growth_percent {
            rules.set_tiberium_growth_percent(percent);
        }
        Ok(rules)
    }
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

pub fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

/// The Teams counts a VERA room offers besides Off: up to 15, two seats a
/// team at 30 seats, as the lobby takes them.
pub const ROOM_TEAMS: std::ops::RangeInclusive<u8> = 2..=15;

/// The teams gamemd's Team list holds, A to D (`team_choices`). A skirmish
/// on a map of eight or fewer starts and a VERA room with Teams Off keep it;
/// it is also where `room_team_label` starts naming teams past D.
pub const NATIVE_TEAMS: u8 = 4;

/// The teams a skirmish Team list holds on a map past gamemd's eight starts,
/// A to O: as many as a VERA room ([`ROOM_TEAMS`]). A map of eight or fewer
/// keeps gamemd's [`NATIVE_TEAMS`].
pub const SKIRMISH_TEAMS: u8 = 15;

impl Default for SkirmishLaunchOptions {
    fn default() -> Self {
        let defaults = GameOptions::default();
        Self {
            starting_credits: defaults.starting_credits,
            unit_count: defaults.unit_count,
            tech_level: defaults.tech_level,
            game_speed: defaults.game_speed,
            default_ai_difficulty: defaults.ai_difficulty,
            short_game: defaults.short_game,
            bases: defaults.bases,
            bridges_destroyable: defaults.bridges_destroyable,
            super_weapons: defaults.super_weapons,
            build_off_ally: defaults.build_off_ally,
            crates: defaults.crates,
            mcv_redeploy: defaults.mcv_redeploy,
            fog_of_war: defaults.fog_of_war,
            shroud: defaults.shroud,
            tiberium_grows: defaults.tiberium_grows,
            multi_engineer: defaults.multi_engineer,
            harvester_truce: defaults.harvester_truce,
            no_harvester_auto_attack: defaults.no_harvester_auto_attack,
            upgrade_crate_limit: defaults.upgrade_crate_limit,
            extra_upgrade_crates: defaults.extra_upgrade_crates,
            computer_takeover: defaults.computer_takeover,
            ally_change_allowed: defaults.ally_change_allowed,
            bans: RoomBans::default(),
            teams: None,
            auto_balance: false,
            queue: Vec::new(),
            host_rules: Default::default(),
            seat_credits: Vec::new(),
        }
    }
}

impl SkirmishLaunchOptions {
    /// Build the launch base from per-match options parsed once from
    /// `[MultiplayerDialogSettings]`. The setup dialog later overrides the
    /// values it exposes as widgets; the remaining fields — tech level and the
    /// non-widget toggles (bases, shroud, tiberium growth, …) — flow straight
    /// through to the match from this base. The rules-owned default AI
    /// difficulty is retained for the global GameOptions mirror; configured
    /// opponent difficulty is copied separately into each HouseState.
    pub fn from_game_options(options: &GameOptions) -> Self {
        Self {
            starting_credits: options.starting_credits,
            unit_count: options.unit_count,
            tech_level: options.tech_level,
            game_speed: options.game_speed,
            default_ai_difficulty: options.ai_difficulty,
            short_game: options.short_game,
            bases: options.bases,
            bridges_destroyable: options.bridges_destroyable,
            super_weapons: options.super_weapons,
            build_off_ally: options.build_off_ally,
            crates: options.crates,
            mcv_redeploy: options.mcv_redeploy,
            fog_of_war: options.fog_of_war,
            shroud: options.shroud,
            tiberium_grows: options.tiberium_grows,
            multi_engineer: options.multi_engineer,
            harvester_truce: options.harvester_truce,
            no_harvester_auto_attack: options.no_harvester_auto_attack,
            upgrade_crate_limit: options.upgrade_crate_limit,
            extra_upgrade_crates: options.extra_upgrade_crates,
            computer_takeover: options.computer_takeover,
            ally_change_allowed: options.ally_change_allowed,
            bans: options.bans,
            teams: None,
            auto_balance: false,
            queue: Vec::new(),
            host_rules: Default::default(),
            seat_credits: Vec::new(),
        }
    }

    /// Gives the seats their own starting credits, replacing any before
    /// ([`checked_seat_credits`]).
    pub fn set_seat_credits(&mut self, seats: Vec<SeatCredits>) -> Result<(), String> {
        self.seat_credits = checked_seat_credits(seats)?;
        Ok(())
    }

    /// The credits the host gave the seat in `row` while `player` (`None`
    /// for an AI) sits there.
    pub fn own_seat_credits(&self, row: u8, player: Option<&str>) -> Option<i32> {
        self.seat_credits
            .iter()
            .find(|seat| seat.row == row && seat.player.as_deref() == player)
            .map(|seat| seat.credits)
    }

    /// What the seat in `row` starts with while `player` sits there: its own
    /// credits, else the room's.
    pub fn seat_starting_credits(&self, row: Option<u8>, player: Option<&str>) -> i32 {
        row.and_then(|row| self.own_seat_credits(row, player))
            .unwrap_or(self.starting_credits)
    }

    pub fn to_game_options(&self, ai_players: i32) -> GameOptions {
        GameOptions {
            short_game: self.short_game,
            bases: self.bases,
            bridges_destroyable: self.bridges_destroyable,
            super_weapons: self.super_weapons,
            build_off_ally: self.build_off_ally,
            crates: self.crates,
            mcv_redeploy: self.mcv_redeploy,
            fog_of_war: self.fog_of_war,
            shroud: self.shroud,
            tiberium_grows: self.tiberium_grows,
            multi_engineer: self.multi_engineer,
            harvester_truce: self.harvester_truce,
            no_harvester_auto_attack: self.no_harvester_auto_attack,
            upgrade_crate_limit: self.upgrade_crate_limit,
            extra_upgrade_crates: self.extra_upgrade_crates,
            computer_takeover: self.computer_takeover,
            ally_change_allowed: self.ally_change_allowed,
            bans: self.bans,
            starting_credits: self.starting_credits,
            unit_count: self.unit_count,
            tech_level: self.tech_level,
            game_speed: self.game_speed,
            ai_difficulty: self.default_ai_difficulty,
            ai_players,
        }
    }
}

/// The options VERA's game room adds to gamemd's: Destroyable Bridges,
/// In-game Allying, Computer Takeover, the bans and Teams, which the room
/// keeps for its next game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomOptions {
    pub bridges_destroyable: bool,
    pub ally_change_allowed: bool,
    pub computer_takeover: bool,
    pub bans: RoomBans,
    pub teams: Option<u8>,
}

/// The session values `[MultiplayerDialogSettings]` seeds that C2's proc
/// (`Dialog0xC2__DlgProc`, `0x0078F7F0`) handles but YR's skirmish and room
/// dialogs never show: Tech Level, Bases (`0x00A8B258`), Fog of War
/// (`0x00A8B31F`), Multi-Engineer (`0x00A8B26C`) and Harvester Truce
/// (`0x00A8B31D`). VERA's Game Options show them, with VERA's own No
/// Harvester Auto-Attack beside Harvester Truce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionOptions {
    pub tech_level: i32,
    pub bases: bool,
    pub fog_of_war: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,
    /// VERA's; no rules key seeds it ([`GameOptions::no_harvester_auto_attack`]).
    pub no_harvester_auto_attack: bool,
    /// VERA's Upgrade Crate Limit ([`GameOptions::upgrade_crate_limit`]).
    pub upgrade_crate_limit: u16,
    /// VERA's Extra Upgrade Crates ([`GameOptions::extra_upgrade_crates`]).
    pub extra_upgrade_crates: bool,
}

/// C2's Short Game click (`Dialog0xC2__DlgProc`, `0x0078FB8D..0x0078FBB0`):
/// a short game needs bases, so ticking it ticks Bases. Only a click does
/// this; values restored from settings stay as they are.
pub fn click_short_game(short_game: &mut bool, bases: &mut bool) {
    *short_game = !*short_game;
    if *short_game {
        *bases = true;
    }
}

/// C2's Bases click (`0x0078FAAA..0x0078FAC9`): unticking it unticks Short
/// Game.
pub fn click_bases(bases: &mut bool, short_game: &mut bool) {
    *bases = !*bases;
    if !*bases {
        *short_game = false;
    }
}

impl Default for SessionOptions {
    fn default() -> Self {
        SkirmishLaunchOptions::default().session_options()
    }
}

impl SkirmishLaunchOptions {
    /// A fresh battle with fog starts with known terrain. Apply this only
    /// when committing a new match so the replay records its initial state
    /// and resumed games keep their own discovery.
    pub fn apply_fog_start(&mut self) {
        if self.fog_of_war {
            self.shroud = false;
        }
    }

    pub fn room_options(&self) -> RoomOptions {
        RoomOptions {
            bridges_destroyable: self.bridges_destroyable,
            ally_change_allowed: self.ally_change_allowed,
            computer_takeover: self.computer_takeover,
            bans: self.bans,
            teams: self.teams,
        }
    }

    pub fn set_room_options(&mut self, room: RoomOptions) {
        self.bridges_destroyable = room.bridges_destroyable;
        self.ally_change_allowed = room.ally_change_allowed;
        self.computer_takeover = room.computer_takeover;
        self.bans = room.bans;
        self.teams = room.teams;
    }

    pub fn session_options(&self) -> SessionOptions {
        SessionOptions {
            tech_level: self.tech_level,
            bases: self.bases,
            fog_of_war: self.fog_of_war,
            multi_engineer: self.multi_engineer,
            harvester_truce: self.harvester_truce,
            no_harvester_auto_attack: self.no_harvester_auto_attack,
            upgrade_crate_limit: self.upgrade_crate_limit,
            extra_upgrade_crates: self.extra_upgrade_crates,
        }
    }

    pub fn set_session_options(&mut self, session: SessionOptions) {
        self.tech_level = session.tech_level;
        self.bases = session.bases;
        self.fog_of_war = session.fog_of_war;
        self.multi_engineer = session.multi_engineer;
        self.harvester_truce = session.harvester_truce;
        self.no_harvester_auto_attack = session.no_harvester_auto_attack;
        self.upgrade_crate_limit = session.upgrade_crate_limit;
        self.extra_upgrade_crates = session.extra_upgrade_crates;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishLocalSlot {
    pub country: LaunchCountry,
    /// When true, `country` is a placeholder to be replaced by a random draw
    /// on the app-owned shell Scenario cursor before map loading.
    pub country_random: bool,
    pub color_index: u8,
    /// When true, `color_index` is a placeholder to be replaced by a random
    /// collision-free color draw during shell session resolution. The raw UI
    /// selection and persisted snapshot retain the Random sentinel.
    pub color_random: bool,
    pub start_position: LaunchStartPosition,
    pub team: LaunchTeam,
}

impl SkirmishLocalSlot {
    /// The seat's side as shell item data (the combos, the LAN and WOL
    /// options): -3 while its player watches, -2 for Random, else the country.
    pub const fn country_shell_value(&self, observer: bool) -> i32 {
        if observer {
            -3
        } else {
            pick_shell_value(self.country_random, self.country.raw_index() as i32)
        }
    }
    /// The seat's colour as shell item data: -2 for Random.
    pub const fn color_shell_value(&self) -> i32 {
        pick_shell_value(self.color_random, self.color_index as i32)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishAiSlot {
    /// Index0..7 in native Session country/color/start/team arrays, before
    /// inactive entries are omitted. This is not a constructed House index.
    #[serde(default = "legacy_raw_ai_slot")]
    pub raw_slot_index: u8,
    pub country: LaunchCountry,
    /// When true, `country` is a placeholder to be replaced by a random draw
    /// on the app-owned shell Scenario cursor before map loading.
    pub country_random: bool,
    pub color_index: u8,
    /// See [`SkirmishLocalSlot::color_random`].
    pub color_random: bool,
    pub start_position: LaunchStartPosition,
    pub team: LaunchTeam,
    pub difficulty: AiDifficulty,
}

impl SkirmishAiSlot {
    /// The seat's picks, as a player's seat holds them.
    pub fn choices(&self) -> SkirmishLocalSlot {
        SkirmishLocalSlot {
            country: self.country,
            country_random: self.country_random,
            color_index: self.color_index,
            color_random: self.color_random,
            start_position: self.start_position,
            team: self.team,
        }
    }

    pub fn set_choices(&mut self, choices: SkirmishLocalSlot) {
        self.country = choices.country;
        self.country_random = choices.country_random;
        self.color_index = choices.color_index;
        self.color_random = choices.color_random;
        self.start_position = choices.start_position;
        self.team = choices.team;
    }

    /// [`SkirmishLocalSlot::country_shell_value`] for an AI, which never
    /// watches.
    pub const fn country_shell_value(&self) -> i32 {
        pick_shell_value(self.country_random, self.country.raw_index() as i32)
    }
    /// [`SkirmishLocalSlot::color_shell_value`].
    pub const fn color_shell_value(&self) -> i32 {
        pick_shell_value(self.color_random, self.color_index as i32)
    }
}

fn legacy_raw_ai_slot() -> u8 {
    u8::MAX
}

/// Native node+6B. Observer=-1; other values are mode-specific player roles
/// (FFA source indices, Siege defender/attacker), independent of team+63/+67.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum LaunchHumanRole {
    Observer,
    Player { group: i32 },
}

impl Default for LaunchHumanRole {
    fn default() -> Self {
        Self::Player { group: 0 }
    }
}
impl LaunchHumanRole {
    pub const fn from_native(value: i32) -> Self {
        if value == -1 {
            Self::Observer
        } else {
            Self::Player { group: value }
        }
    }
    pub const fn native_value(self) -> i32 {
        match self {
            Self::Observer => -1,
            Self::Player { group } => group,
        }
    }
    pub const fn from_observer(observer: bool) -> Self {
        if observer {
            Self::Observer
        } else {
            Self::Player { group: 0 }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "SkirmishHumanSlotInput")]
pub struct SkirmishHumanSlot {
    /// Visible A8DA90 binding, independent of source-list membership. A host
    /// kick clears this binding immediately; type10 later removes the source
    /// node. Until then it still participates in native Start/assignment logic.
    pub raw_slot_index: Option<u8>,
    pub name: String,
    pub slot: SkirmishLocalSlot,
    pub role: LaunchHumanRole,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishHumanSlotInput {
    #[serde(default = "legacy_human_row")]
    raw_slot_index: Option<u8>,
    name: String,
    slot: SkirmishLocalSlot,
    #[serde(default)]
    role: Option<LaunchHumanRole>,
    #[serde(default)]
    observer: Option<bool>,
}
fn legacy_human_row() -> Option<u8> {
    Some(u8::MAX)
}

impl TryFrom<SkirmishHumanSlotInput> for SkirmishHumanSlot {
    type Error = String;
    fn try_from(input: SkirmishHumanSlotInput) -> Result<Self, Self::Error> {
        let role = match (input.role, input.observer) {
            (Some(role), None) => role,
            (None, Some(observer)) => LaunchHumanRole::from_observer(observer),
            (None, None) => LaunchHumanRole::default(),
            (Some(_), Some(_)) => {
                return Err("human role and legacy observer cannot both be supplied".into());
            }
        };
        if matches!(role, LaunchHumanRole::Player { group: -1 }) {
            return Err("native role-1 must use Observer".into());
        }
        Ok(Self {
            raw_slot_index: input.raw_slot_index,
            name: input.name,
            slot: input.slot,
            role,
        })
    }
}
impl SkirmishHumanSlot {
    /// CreateHouses687F66..687F84 retains source order for equal colors.
    /// VERA's LAN transport nodes are local-first, so the admitted host row
    /// supplies the shared source order when a color is reused.
    /// Unbound editable nodes keep their source order until the roster arrives.
    pub fn house_source_order(&self, source_index: usize) -> u8 {
        self.raw_slot_index.unwrap_or(source_index as u8)
    }

    pub const fn is_observer(&self) -> bool {
        matches!(self.role, LaunchHumanRole::Observer)
    }
    pub fn set_observer(&mut self, observer: bool) {
        if observer {
            self.role = LaunchHumanRole::Observer;
        } else if self.is_observer() {
            self.role = LaunchHumanRole::default();
        }
    }
}

/// VERA: a computer seat a bot module plays (RFC 0001 6j). The launch
/// names the bot's file and the SHA-256 of its bytes; every game reads the
/// file from its own Bots folder (`crate::bot_files`) and refuses the match
/// when it is missing or differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotSeat {
    /// The opponent's `raw_slot_index`.
    pub raw_slot_index: u8,
    /// A bare file name ending in `.wasm` ([`valid_bot_file_name`]).
    pub file: String,
    /// 64 lowercase hex digits.
    pub sha256: String,
    /// Host-selected read/write contract. Absent in older launches, which
    /// therefore keep the original open module behavior.
    #[serde(default, skip_serializing_if = "BotSeatPolicy::is_compatibility")]
    pub policy: BotSeatPolicy,
}

/// How the host treats a bot seat (host-selected; never guest-selectable).
/// `Compatibility` is the historical open simulation-module contract.
/// `StandardPlayer` narrows reads, writes, orders and event subscriptions to
/// the seat's ordinary-player view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BotSeatPolicy {
    #[default]
    Compatibility,
    StandardPlayer,
}

impl BotSeatPolicy {
    /// Also the serde predicate that keeps old bot-seat JSON byte-identical.
    pub const fn is_compatibility(&self) -> bool {
        matches!(self, Self::Compatibility)
    }

    pub const fn is_standard_player(self) -> bool {
        matches!(self, Self::StandardPlayer)
    }

    /// The extra checksum byte; compatible seats add none, so historical
    /// checksums stay unchanged.
    pub const fn checksum_tag(self) -> Option<u8> {
        match self {
            Self::Compatibility => None,
            Self::StandardPlayer => Some(1),
        }
    }
}

/// The longest bot file name a launch admits, in bytes.
pub const MAX_BOT_FILE_NAME: usize = 64;

/// A bot file name a launch admits: a bare name of at most
/// [`MAX_BOT_FILE_NAME`] bytes ending in `.wasm` (any case), of ASCII letters,
/// digits, `-`, `_`, `.` and spaces, starting with a letter or digit. It names
/// a file in the Bots folder and never a folder, so a network launch cannot
/// point a game anywhere else.
pub fn valid_bot_file_name(name: &str) -> bool {
    let stem_len = name.len().saturating_sub(".wasm".len());
    name.len() <= MAX_BOT_FILE_NAME
        && stem_len > 0
        && name
            .get(stem_len..)
            .is_some_and(|ext| ext.eq_ignore_ascii_case(".wasm"))
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b' '))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "SkirmishLaunchSessionInput")]
pub struct SkirmishLaunchSession {
    pub mode: SkirmishLaunchMode,
    pub selected_map_file: Option<String>,
    /// Native NodeNameType source order, before CreateHouses sorts by color.
    /// LAN nodes remain local-first; admitted rows supply shared equal-color
    /// House order. This client's identity remains an index, never inferred
    /// from a display name or House order.
    pub humans: Vec<SkirmishHumanSlot>,
    pub local_player_index: usize,
    /// Session+A8B274 declared computer count. Usually equals active rows;
    /// Cooperative5C30C0 writes it before a failing stage lookup, leaving rows.
    pub ai_player_count: i32,
    pub opponents: Vec<SkirmishAiSlot>,
    /// Only historical inputs can carry constructor rows their compact seats
    /// do not describe. Ordinary setups always derive them from current rows.
    recorded_house_roster: Option<Box<RecordedHouseRoster>>,
    pub options: SkirmishLaunchOptions,
    /// VERA: the computer seats (their `raw_slot_index`) the room gave to
    /// the mod's AI module ("mod AI", RFC 0001 section 6i). Such a house
    /// starts with every domain claimed by the mod module when the mod is a
    /// controller; otherwise the native AI plays it. Left out while empty,
    /// so a launch without such seats serializes as before.
    pub mod_ai_slots: Vec<u8>,
    /// Explicit Original AI overrides for comparisons and recorded seats.
    /// New Easy, Medium and Brutal seats already use Original AI.
    pub original_ai_slots: Vec<u8>,
    /// Historical seats played by the earlier VERA commander. Only
    /// replays and controlled comparisons request this profile.
    pub legacy_commander_slots: Vec<u8>,
    /// VERA seats that use the pre-commander team AI. Historical replays
    /// and benchmark matches set this before the houses generate their bases.
    pub previous_vera_slots: Vec<u8>,
    /// VERA: the computer seats bot modules play (RFC 0001 6j), in seat
    /// order, written only through [`Self::set_bot_seats`]. Left out while
    /// empty, so a launch without bots serializes, and so hashes, as before;
    /// with them every network peer's launch carries each seat's digest.
    bot_seats: Vec<BotSeat>,
    /// Local replay reconstruction only. Never deserialized from a room or
    /// included in an ordinary launch. The blueprint still names each seat.
    replay_bot_inputs: bool,
}

#[derive(Debug, Clone)]
struct RecordedHouseRoster {
    constructor: PreFillHouseRoster,
    /// The projection of the compact seats when the record was decoded.
    /// Editing those seats selects their new projection. Moving the replay
    /// file or changing this client's local index preserves its constructor.
    rows_at_decode: PreFillHouseRoster,
}

/// Preserve the launch field order: direct-spawn admission hashes its JSON bytes.
/// Equality uses these same effective fields across recorded and fresh launches.
#[derive(Serialize, PartialEq, Eq)]
#[serde(rename = "SkirmishLaunchSession")]
struct LaunchSessionView<'a> {
    mode: &'a SkirmishLaunchMode,
    selected_map_file: Option<&'a str>,
    humans: &'a [SkirmishHumanSlot],
    local_player_index: usize,
    ai_player_count: i32,
    opponents: &'a [SkirmishAiSlot],
    pre_fill_house_roster: Cow<'a, PreFillHouseRoster>,
    options: &'a SkirmishLaunchOptions,
    #[serde(skip_serializing_if = "no_seats")]
    mod_ai_slots: &'a [u8],
    #[serde(skip_serializing_if = "no_seats")]
    original_ai_slots: &'a [u8],
    #[serde(skip_serializing_if = "no_seats")]
    legacy_commander_slots: &'a [u8],
    #[serde(skip_serializing_if = "no_seats")]
    previous_vera_slots: &'a [u8],
    #[serde(skip_serializing_if = "no_bots")]
    bot_seats: &'a [BotSeat],
}

fn no_seats(slots: &&[u8]) -> bool {
    slots.is_empty()
}

fn no_bots(seats: &&[BotSeat]) -> bool {
    seats.is_empty()
}

/// The name the launch gives the house of opponent `index` (in
/// [`SkirmishLaunchSession::opponents`] order): `Computer<index + 1>`.
pub fn computer_house_name(index: usize) -> String {
    format!("Computer{}", index + 1)
}

impl Serialize for SkirmishLaunchSession {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.view().serialize(serializer)
    }
}

impl PartialEq for SkirmishLaunchSession {
    fn eq(&self, other: &Self) -> bool {
        self.view() == other.view()
    }
}

impl Eq for SkirmishLaunchSession {}

/// Decode old capture/profile inputs once at the boundary. The runtime and
/// newly serialized form have only the canonical ordered human vector.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishLaunchSessionInput {
    mode: SkirmishLaunchMode,
    selected_map_file: Option<String>,
    #[serde(default)]
    humans: Option<Vec<SkirmishHumanSlot>>,
    #[serde(default)]
    local_player_index: usize,
    #[serde(default)]
    player_name: Option<String>,
    #[serde(default)]
    local: Option<SkirmishLocalSlot>,
    #[serde(default)]
    ai_player_count: Option<i32>,
    opponents: Vec<SkirmishAiSlot>,
    pre_fill_house_roster: PreFillHouseRoster,
    options: SkirmishLaunchOptions,
    #[serde(default)]
    mod_ai_slots: Vec<u8>,
    #[serde(default)]
    original_ai_slots: Vec<u8>,
    #[serde(default)]
    legacy_commander_slots: Vec<u8>,
    #[serde(default)]
    previous_vera_slots: Vec<u8>,
    #[serde(default)]
    bot_seats: Vec<BotSeat>,
}

impl TryFrom<SkirmishLaunchSessionInput> for SkirmishLaunchSession {
    type Error = String;

    fn try_from(input: SkirmishLaunchSessionInput) -> Result<Self, Self::Error> {
        let mut humans = match (input.humans, input.player_name, input.local) {
            (Some(humans), None, None) => humans,
            (None, Some(name), Some(slot)) if input.local_player_index == 0 => {
                vec![SkirmishHumanSlot {
                    raw_slot_index: Some(0),
                    name,
                    slot,
                    role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
                }]
            }
            _ => {
                return Err(
                    "launch requires humans or the legacy player_name/local pair, never both"
                        .into(),
                );
            }
        };
        if input.local_player_index >= humans.len() {
            return Err("launch local_player_index is outside the human roster".into());
        }
        for (index, human) in humans.iter_mut().enumerate() {
            if human.raw_slot_index == Some(u8::MAX) {
                human.raw_slot_index = Some(index as u8);
            }
        }
        let mut opponents = input.opponents;
        for (index, opponent) in opponents.iter_mut().enumerate() {
            if opponent.raw_slot_index == u8::MAX {
                opponent.raw_slot_index = (index + 1) as u8;
            }
        }
        opponents.sort_by_key(|opponent| opponent.raw_slot_index);
        if opponents
            .iter()
            .any(|opponent| opponent.raw_slot_index >= SKIRMISH_MAX_SLOT_COUNT as u8)
            || opponents
                .windows(2)
                .any(|pair| pair[0].raw_slot_index == pair[1].raw_slot_index)
        {
            return Err(
                "launch AI raw slot indices must be distinct and inside the Skirmish rows".into(),
            );
        }
        let mut session = Self::from_rows(
            input.mode,
            input.selected_map_file,
            humans,
            input.local_player_index,
            opponents,
            input.options,
        );
        if let Some(declared_ai) = input.ai_player_count {
            session.ai_player_count = declared_ai;
        }
        session.retain_recorded_house_roster(input.pre_fill_house_roster);
        session.mod_ai_slots = input.mod_ai_slots;
        session.original_ai_slots = input.original_ai_slots;
        session.legacy_commander_slots = input.legacy_commander_slots;
        session.previous_vera_slots = input.previous_vera_slots;
        session.set_bot_seats(input.bot_seats)?;
        Ok(session)
    }
}

/// Staged shell assignment copy used by the app's native-order close
/// transaction. Keeping the phases explicit lets snapshot Slot packing occur
/// after local country but before local colour without mutating raw controls.
pub struct ShellRandomAssignmentState {
    resolved: SkirmishLaunchSession,
    used_colors: Vec<u8>,
    /// The colours the lobby lists, which a random colour is drawn from.
    colors: SkirmishColorMode,
}

impl ShellRandomAssignmentState {
    pub fn new(session: &SkirmishLaunchSession, colors: SkirmishColorMode) -> Self {
        let mut used_colors = Vec::new();
        used_colors.extend(
            session
                .humans
                .iter()
                .filter(|human| !human.is_observer() && !human.slot.color_random)
                .map(|human| human.slot.color_index),
        );
        for opponent in &session.opponents {
            if !opponent.color_random {
                used_colors.push(opponent.color_index);
            }
        }
        let mut resolved = session.clone();
        resolved
            .opponents
            .sort_by_key(|opponent| opponent.raw_slot_index);
        Self {
            resolved,
            used_colors,
            colors,
        }
    }

    pub fn resolve_local_country<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        self.resolve_human_country(self.resolved.local_player_index, rng, draw_country)
    }

    fn resolve_human_country<E>(
        &mut self,
        index: usize,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        let slot = &mut self.resolved.humans[index].slot;
        if slot.country_random {
            slot.country = draw_country(RandomCountryRole::Human, rng)?;
            slot.country_random = false;
        }
        Ok(())
    }

    /// Materialize the AI assignment arrays after the local-country phase.
    /// The app close transaction starts with an empty opponent list so this
    /// write occurs at the same native phase as the raw persisted Slot pack.
    pub fn pack_ai_assignments(&mut self, opponents: &[SkirmishAiSlot]) {
        debug_assert!(self.resolved.opponents.is_empty());
        self.resolved.ai_player_count = opponents.len() as i32;
        self.resolved.opponents = opponents.to_vec();
        self.resolved
            .opponents
            .sort_by_key(|opponent| opponent.raw_slot_index);
        self.used_colors.extend(
            opponents
                .iter()
                .filter(|opponent| !opponent.color_random)
                .map(|opponent| opponent.color_index),
        );
    }

    pub fn resolve_local_color(&mut self, rng: &mut SimRng) {
        self.resolve_human_color(self.resolved.local_player_index, rng);
    }

    fn resolve_human_color(&mut self, index: usize, rng: &mut SimRng) {
        let slot = &mut self.resolved.humans[index].slot;
        if slot.color_random {
            let color = draw_collision_free_color(rng, &self.used_colors, self.colors);
            slot.color_index = color;
            slot.color_random = false;
            self.used_colors.push(color);
        }
    }

    /// ProcessRandomAssignments69B8E8..69B9C5 walks human source order,
    /// before CreateHouses sorts by resolved color. Observer normalization at
    /// 69B974 consumes neither country nor color draws.
    pub fn resolve_humans<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        for index in 0..self.resolved.humans.len() {
            let human = &mut self.resolved.humans[index];
            if human.is_observer() {
                human.slot.country = LaunchCountry::America;
                human.slot.country_random = false;
                human.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
                human.slot.color_random = false;
                continue;
            }
            self.resolve_human_country(index, rng, draw_country)?;
            self.resolve_human_color(index, rng);
        }
        Ok(())
    }

    pub fn resolve_ai<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        for (index, opponent) in self.resolved.opponents.iter_mut().enumerate() {
            if opponent.country_random {
                opponent.country = draw_country(RandomCountryRole::Ai { index }, rng)?;
                opponent.country_random = false;
            }
            if opponent.color_random {
                let color = draw_collision_free_color(rng, &self.used_colors, self.colors);
                opponent.color_index = color;
                opponent.color_random = false;
                self.used_colors.push(color);
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> SkirmishLaunchSession {
        self.resolved.use_live_house_rows();
        self.resolved
    }
}

impl SkirmishLaunchSession {
    /// A fresh setup. The physical House constructors follow its current seats.
    pub fn from_rows(
        mode: SkirmishLaunchMode,
        selected_map_file: Option<String>,
        humans: Vec<SkirmishHumanSlot>,
        local_player_index: usize,
        opponents: Vec<SkirmishAiSlot>,
        options: SkirmishLaunchOptions,
    ) -> Self {
        Self {
            mode,
            selected_map_file,
            humans,
            local_player_index,
            ai_player_count: opponents.len() as i32,
            opponents,
            recorded_house_roster: None,
            options,
            mod_ai_slots: Vec::new(),
            original_ai_slots: Vec::new(),
            legacy_commander_slots: Vec::new(),
            previous_vera_slots: Vec::new(),
            bot_seats: Vec::new(),
            replay_bot_inputs: false,
        }
    }

    /// Fresh matches use the selected opponent. Recorded and benchmark
    /// seats can explicitly reproduce an older controller.
    pub fn computer_profile(&self, opponent: &SkirmishAiSlot) -> crate::rules::vera_ai::AiProfile {
        use crate::rules::vera_ai::AiProfile;
        let slot = opponent.raw_slot_index;
        if self.original_ai_slots.contains(&slot) {
            return AiProfile::Original;
        }
        if self.previous_vera_slots.contains(&slot) || self.legacy_commander_slots.contains(&slot) {
            return AiProfile::Vera;
        }
        match opponent.difficulty {
            AiDifficulty::Easy | AiDifficulty::Normal | AiDifficulty::Hard => AiProfile::Original,
            AiDifficulty::Vera => AiProfile::Adaptive,
        }
    }

    /// Seats bot modules (RFC 0001 6j), checked: each on a distinct computer
    /// seat of this launch that is no "mod AI" seat, with a valid file name
    /// and digest. Kept in seat order.
    pub fn set_bot_seats(&mut self, mut seats: Vec<BotSeat>) -> Result<(), String> {
        seats.sort_by_key(|seat| seat.raw_slot_index);
        for (index, seat) in seats.iter().enumerate() {
            let number = u16::from(seat.raw_slot_index) + 1;
            if !self
                .opponents
                .iter()
                .any(|opponent| opponent.raw_slot_index == seat.raw_slot_index)
            {
                return Err(format!("bot seat {number} is no computer player"));
            }
            if index > 0 && seats[index - 1].raw_slot_index == seat.raw_slot_index {
                return Err(format!("seat {number} has two bots"));
            }
            if self.mod_ai_slots.contains(&seat.raw_slot_index) {
                return Err(format!("seat {number} is both a bot and a mod AI seat"));
            }
            if !valid_bot_file_name(&seat.file) {
                return Err(format!(
                    "bot seat {number}: {:?} is not a bot file name (a .wasm file name, no folder)",
                    seat.file
                ));
            }
            if !crate::util::transfer_digest::valid_source_sha256(&seat.sha256) {
                return Err(format!(
                    "bot seat {number}: the digest is not 64 lowercase hex digits"
                ));
            }
        }
        self.bot_seats = seats;
        Ok(())
    }

    /// Copy per-seat AI controller overrides and Wasm bot assignments from
    /// `source` onto a resolved launch session built from the same opponent
    /// rows. Exhaustively matches every field on [`SkirmishLaunchSession`] so
    /// adding a new field requires deciding whether it carries across shell
    /// resolution.
    pub fn copy_ai_controller_metadata_from(&mut self, source: &Self) -> Result<(), String> {
        let Self {
            mode: _,
            selected_map_file: _,
            humans: _,
            local_player_index: _,
            ai_player_count: _,
            opponents: _,
            recorded_house_roster: _,
            options: _,
            mod_ai_slots,
            original_ai_slots,
            legacy_commander_slots,
            previous_vera_slots,
            bot_seats,
            replay_bot_inputs,
        } = source;
        self.replay_bot_inputs = *replay_bot_inputs;
        self.mod_ai_slots = mod_ai_slots.clone();
        self.original_ai_slots = original_ai_slots.clone();
        self.legacy_commander_slots = legacy_commander_slots.clone();
        self.previous_vera_slots = previous_vera_slots.clone();
        if !bot_seats.is_empty() {
            self.set_bot_seats(bot_seats.clone())?;
        }
        Ok(())
    }

    /// The bot seats, as [`Self::set_bot_seats`] admitted them.
    pub fn bot_seats(&self) -> &[BotSeat] {
        &self.bot_seats
    }

    pub fn retain_replay_bot_inputs(&mut self) {
        self.replay_bot_inputs = true;
    }

    pub fn uses_replay_bot_inputs(&self) -> bool {
        self.replay_bot_inputs
    }

    /// The bot seats with the name the launch gives each one's house
    /// (`Computer<n>`, in opponent order), in seat order.
    pub fn bot_houses(&self) -> Vec<(&BotSeat, String)> {
        self.bot_seats
            .iter()
            .filter_map(|seat| {
                let index = self
                    .opponents
                    .iter()
                    .position(|opponent| opponent.raw_slot_index == seat.raw_slot_index)?;
                Some((seat, computer_house_name(index)))
            })
            .collect()
    }

    /// Whether the match seats a house the computer runs: a computer
    /// player, or Cooperative's, whose declared count can outlast its rows.
    /// VERA: a network match that seats none reads the original AI INI
    /// (`retail_sources::match_ai_file`).
    pub fn seats_computers(&self) -> bool {
        self.ai_player_count > 0
            || !self.opponents.is_empty()
            || self.mode.class == crate::skirmish_modes::MpModeClass::Cooperative
    }

    /// The houses of the "mod AI" seats ([`Self::mod_ai_slots`]), by the
    /// name the launch gives each computer house (`Computer<n>`, in
    /// opponent order).
    pub fn mod_ai_house_names(&self) -> Vec<String> {
        self.opponents
            .iter()
            .enumerate()
            .filter(|(_, opponent)| self.mod_ai_slots.contains(&opponent.raw_slot_index))
            .map(|(index, _)| computer_house_name(index))
            .collect()
    }

    fn view(&self) -> LaunchSessionView<'_> {
        LaunchSessionView {
            mode: &self.mode,
            selected_map_file: self.selected_map_file.as_deref(),
            humans: &self.humans,
            local_player_index: self.local_player_index,
            ai_player_count: self.ai_player_count,
            opponents: &self.opponents,
            pre_fill_house_roster: self.pre_fill_house_roster(),
            options: &self.options,
            mod_ai_slots: &self.mod_ai_slots,
            original_ai_slots: &self.original_ai_slots,
            legacy_commander_slots: &self.legacy_commander_slots,
            previous_vera_slots: &self.previous_vera_slots,
            bot_seats: &self.bot_seats,
        }
    }

    pub fn retain_recorded_house_roster(&mut self, constructor: PreFillHouseRoster) {
        let rows_at_decode = self.roster_from_rows();
        self.recorded_house_roster = (constructor != rows_at_decode).then(|| {
            Box::new(RecordedHouseRoster {
                constructor,
                rows_at_decode,
            })
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recorded_house_roster_for_test(&mut self, roster: PreFillHouseRoster) {
        self.retain_recorded_house_roster(roster);
    }

    /// An editable room adopts the received seats as its constructor authority.
    pub fn use_live_house_rows(&mut self) {
        self.recorded_house_roster = None;
    }

    /// Native pre-compaction constructor order. Historical descriptors may
    /// record extra observers or different physical AI slots; honor those
    /// as long as the rows still describe the setup that was decoded.
    pub fn pre_fill_house_roster(&self) -> Cow<'_, PreFillHouseRoster> {
        let current = self.roster_from_rows();
        if let Some(recorded) = &self.recorded_house_roster
            && recorded.rows_at_decode == current
        {
            return Cow::Borrowed(&recorded.constructor);
        }
        Cow::Owned(current)
    }

    /// The all-allied scan (BC 5DD0EA, C2 0x79071E after team copy 5E9E00):
    /// only a nonobserver human in raw row 0 seeds the comparison. An observer
    /// there bypasses this native gate; do not invent all-pairs. VERA shared
    /// control: a player sharing a House plays its leader's team. VERA's
    /// room where only AI play: they are allied when all are on one team.
    pub fn all_allied(&self) -> bool {
        let playing: Vec<_> = self
            .humans_with_house_leaders()
            .filter(|(_, human, _)| human.raw_slot_index.is_some() && !human.is_observer())
            .map(|(_, human, leader)| (human.raw_slot_index, self.humans[leader].slot.team))
            .collect();
        if playing.is_empty() {
            let team = self.opponents.first().map(|ai| ai.team);
            return matches!(team, Some(LaunchTeam::Team(_)))
                && self.opponents.iter().all(|ai| Some(ai.team) == team)
                && !self.mode.class.policy().permits_all_allied;
        }
        let Some(&(_, LaunchTeam::Team(team))) = playing.iter().find(|(row, _)| *row == Some(0))
        else {
            return false;
        };
        let same_humans = playing
            .iter()
            .all(|(_, house_team)| *house_team == LaunchTeam::Team(team));
        let same_ai = self
            .opponents
            .iter()
            .all(|ai| ai.team == LaunchTeam::Team(team));
        same_humans && same_ai && !self.mode.class.policy().permits_all_allied
    }

    /// FreeForAll5C5D40's roles: each non-observer node+6B is its source index.
    pub fn free_for_all_source_roles(&self) -> Vec<(usize, LaunchHumanRole)> {
        self.humans
            .iter()
            .enumerate()
            .filter(|(_, human)| !human.is_observer())
            .map(|(source, _)| {
                (
                    source,
                    LaunchHumanRole::Player {
                        group: source as i32,
                    },
                )
            })
            .collect()
    }

    /// Human source index, seat and House leader in the launch's human order.
    /// With VERA shared starts, the lowest admitted row on a waypoint leads;
    /// a tie keeps vector order. Every other human leads their own House.
    /// Gamemd's setup refuses an occupied start (0x005E9720).
    pub fn humans_with_house_leaders(
        &self,
    ) -> impl Iterator<Item = (usize, &SkirmishHumanSlot, usize)> {
        let mut leaders = [None; 256];
        for (index, human) in self.humans.iter().enumerate() {
            if let Some(start) = self.shared_start(human) {
                let entry = &mut leaders[usize::from(start)];
                let rank = (human.house_source_order(index), index);
                if entry.is_none_or(|leader| rank < leader) {
                    *entry = Some(rank);
                }
            }
        }
        self.humans.iter().enumerate().map(move |(index, human)| {
            let leader = self
                .shared_start(human)
                .and_then(|start| leaders[usize::from(start)])
                .map_or(index, |(_, leader)| leader);
            (index, human, leader)
        })
    }

    fn shared_start(&self, human: &SkirmishHumanSlot) -> Option<u8> {
        if self.mode.class.policy().shared_start_positions
            && human.raw_slot_index.is_some()
            && !human.is_observer()
            && let LaunchStartPosition::Position(start) = human.slot.start_position
        {
            Some(start)
        } else {
            None
        }
    }

    /// A seated player's explicit start can be shared when the mode policy allows it.
    pub fn shares_start(&self, human: &SkirmishHumanSlot) -> bool {
        self.shared_start(human).is_some()
    }

    /// One playing human per occupied start, except in Cooperative where
    /// the mission still reserves both partners' scripted positions.
    /// VERA: the seats that build an army's House, in row order: each
    /// shared House's leader and each AI, with the person on it (`None` for
    /// an AI). Spectators and players sharing another's start are left out.
    pub fn army_seats(&self) -> Vec<(u8, Option<&str>)> {
        let mut seats: Vec<_> = self
            .humans_with_house_leaders()
            .filter(|(index, human, leader)| index == leader && !human.is_observer())
            .filter_map(|(_, human, _)| Some((human.raw_slot_index?, Some(human.name.as_str()))))
            .chain(self.opponents.iter().map(|ai| (ai.raw_slot_index, None)))
            .collect();
        seats.sort_unstable_by_key(|&(row, _)| row);
        seats.dedup_by_key(|&mut (row, _)| row);
        seats
    }

    pub fn human_start_owners(&self) -> impl Iterator<Item = &SkirmishHumanSlot> {
        let cooperative = self.mode.class.uses_cooperative_setup();
        self.humans_with_house_leaders()
            .filter(move |(index, human, leader)| {
                !human.is_observer() && (cooperative || index == leader)
            })
            .map(|(_, human, _)| human)
    }

    /// VERA: whether players share bases, as a network room with Teams set
    /// seats more players than its map has starts and Team Starts puts a
    /// team's players on its starts together. Its people on one start share
    /// a House ([`Self::humans_with_house_leaders`]); each AI keeps its own House and
    /// starts beside them (`scenario_bootstrap`'s Battle start assignment).
    pub fn shares_bases(&self) -> bool {
        self.options.teams.is_some() && self.mode.class.policy().shared_start_positions
    }

    /// Gather688415..42F combines source-human nonobservers with Session's
    /// declared AI count, independently of how many AI rows construct Houses.
    /// A shared House counts once.
    pub fn required_start_count(&self) -> usize {
        self.pre_fill_house_roster()
            .required_start_count(self.ai_player_count)
    }

    /// CreateHouses visits shared-House leaders in signed color/source order
    /// and the active raw AI rows in slot order, retaining intervening gaps.
    fn roster_from_rows(&self) -> PreFillHouseRoster {
        let humans = self
            .humans_with_house_leaders()
            .filter(|(index, _, leader)| index == leader)
            .map(|(index, human, _)| PreFillHumanHouse {
                priority: i32::from(human.slot.color_index),
                source_order: human.house_source_order(index),
                observer: human.is_observer(),
            })
            .collect();
        let ai_rows = self
            .opponents
            .iter()
            .map(|ai| usize::from(ai.raw_slot_index) + 1)
            .max()
            .unwrap_or(0)
            .max(SKIRMISH_PLAYER_SLOT_COUNT);
        let mut ai: Vec<_> = (0..ai_rows)
            .map(|index| PreFillAiHouseSlot {
                slot_index: index as u8,
                valid: false,
            })
            .collect();
        for opponent in &self.opponents {
            ai[usize::from(opponent.raw_slot_index)].valid = true;
        }
        PreFillHouseRoster::new(humans, ai)
    }

    pub fn house_roster_is_consistent(&self) -> bool {
        self.recorded_house_roster
            .as_ref()
            .is_none_or(|recorded| self.roster_from_rows() != recorded.rows_at_decode)
    }

    pub fn local_player(&self) -> &SkirmishHumanSlot {
        &self.humans[self.local_player_index]
    }

    pub fn local_player_mut(&mut self) -> &mut SkirmishHumanSlot {
        &mut self.humans[self.local_player_index]
    }

    pub fn local_slot(&self) -> &SkirmishLocalSlot {
        &self.local_player().slot
    }

    pub fn local_slot_mut(&mut self) -> &mut SkirmishLocalSlot {
        &mut self.local_player_mut().slot
    }

    /// Resolve every slot left on "random country"/"random color" using the
    /// verified ordinary selected-mode Scenario-RNG order:
    /// **all humans first, then all AI slots**, and **within each slot country
    /// before color**. A stock country draw uses the active edition's playable
    /// range. Each random color is one inclusive `(0, 7)` draw repeated until
    /// it does not collide with an already-assigned color.
    /// Slots that already hold a concrete value are left untouched and consume
    /// no draw, so the stream only advances for the slots that requested random.
    /// This form lists YR's eight colours only.
    ///
    /// The supplied RNG must be the app-owned frontend/process Scenario cursor,
    /// never the freshly seeded gameplay cursor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn resolve_shell_random_assignments(&self, rng: &mut SimRng) -> Self {
        self.resolve_shell_random_assignments_with(rng, |_, rng| LaunchCountry::draw_stock(rng))
    }

    /// Resolve shell assignments while delegating country selection to the
    /// selected MPModes authority. Cooperative uses this hook for eligibility
    /// retries; colours remain here so every rejected country candidate shifts
    /// the following colour draw.
    #[cfg(any(test, feature = "test-support"))]
    pub fn resolve_shell_random_assignments_with(
        &self,
        rng: &mut SimRng,
        mut draw_country: impl FnMut(RandomCountryRole, &mut SimRng) -> LaunchCountry,
    ) -> Self {
        match self.try_resolve_shell_random_assignments_with(rng, |role, rng| {
            Ok::<_, std::convert::Infallible>(draw_country(role, rng))
        }) {
            Ok(resolved) => resolved,
            Err(never) => match never {},
        }
    }

    /// Fallible form of shell assignment resolution for selected-mode country
    /// authorities whose data can be malformed. An error stops the transaction
    /// immediately, retaining draws already consumed but making no later
    /// country or colour calls.
    #[cfg(any(test, feature = "test-support"))]
    pub fn try_resolve_shell_random_assignments_with<E>(
        &self,
        rng: &mut SimRng,
        mut draw_country: impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<Self, E> {
        let mut state = ShellRandomAssignmentState::new(self, SkirmishColorMode::VANILLA);

        // Phase A: source-order humans, COUNTRY then COLOR per node.
        state.resolve_humans(rng, &mut draw_country)?;

        // Phase B: AI slots in order — each COUNTRY then COLOR.
        state.resolve_ai(rng, &mut draw_country)?;

        Ok(state.finish())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomCountryRole {
    Human,
    Ai { index: usize },
}

/// Draw a lobby colour no slot holds.
///
/// While one of YR's eight is free the draw is gamemd's: an inclusive `(0, 7)`
/// draw repeated until it lands on a free colour, each retry advancing the
/// supplied Scenario stream once. A match of eight players or fewer therefore
/// keeps the native colours, retries and RNG order unless a player picked an
/// extra colour by hand. The native loop cannot end once all eight are held,
/// so from there VERA draws once among the listed colours with the fewest
/// holders: its unused extra colours first, and a reused colour only when the
/// lobby lists none that is free.
fn draw_collision_free_color(rng: &mut SimRng, used: &[u8], colors: SkirmishColorMode) -> u8 {
    if (0..HOUSE_COLOR_COUNT as u8).all(|color| used.contains(&color)) {
        let holders = |color: u8| used.iter().filter(|&&held| held == color).count();
        let listed: Vec<u8> = colors.lobby_priorities().collect();
        let fewest = listed
            .iter()
            .map(|&color| holders(color))
            .min()
            .expect("a lobby lists YR's eight colours");
        let available: Vec<u8> = listed
            .into_iter()
            .filter(|&color| holders(color) == fewest)
            .collect();
        return available[rng.next_range_u32_inclusive(0, available.len() as u32 - 1) as usize];
    }
    loop {
        let color = rng.next_range_u32_inclusive(0, 7) as u8;
        if !used.contains(&color) {
            return color;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchValidationError {
    NoSelectedMap,
    NoSelectedMode {
        mode_id: i32,
    },
    NoEnabledOpponent,
    MapCapacityExceeded {
        capacity: i32,
        requested_players: usize,
    },
    SameExplicitTeam {
        team: u8,
    },
    InvalidColorIndex {
        slot: usize,
        color_index: usize,
    },
    InvalidStartPosition {
        slot: usize,
        position: u8,
    },
    /// VERA: a bot seat the launch cannot hold (RFC 0001 6j), with why.
    InvalidBotSeat(String),
}

/// A Battle session on `selected_map_file`: the local player against one
/// computer house for each of `opponents` (its country and difficulty), every
/// house on a start the launch draws.
pub fn battle_session(
    selected_map_file: &str,
    opponents: &[(LaunchCountry, AiDifficulty)],
) -> SkirmishLaunchSession {
    SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode::stock(BATTLE_MODE_ID).expect("stock Battle row"),
        Some(selected_map_file.to_string()),
        vec![SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Player".to_string(),
            slot: SkirmishLocalSlot {
                country: LaunchCountry::America,
                country_random: false,
                color_index: 0,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
            },
            role: LaunchHumanRole::from_observer(false),
        }],
        0,
        opponents
            .iter()
            .enumerate()
            .map(|(slot, &(country, difficulty))| SkirmishAiSlot {
                raw_slot_index: (slot + 1) as u8,
                country,
                country_random: false,
                color_index: slot as u8 + 1,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
                difficulty,
            })
            .collect(),
        SkirmishLaunchOptions::default(),
    )
}

#[cfg(all(test, tests_skirmish_launch))]
mod tests {
    use super::*;

    /// A room without seat credits sends what it sent before them; with
    /// them each seat's amount travels, and a launch takes only rows inside
    /// the Skirmish rows, each once, with an admitted amount.
    #[test]
    fn seat_credits_travel_with_the_options_and_are_checked() {
        let mut options = SkirmishLaunchOptions::default();
        let plain = serde_json::to_value(&options).unwrap();
        assert!(plain.get("seat_credits").is_none());
        options
            .set_seat_credits(vec![
                SeatCredits {
                    row: 3,
                    player: None,
                    credits: 10950,
                },
                SeatCredits {
                    row: 0,
                    player: Some("Host".into()),
                    credits: 9050,
                },
            ])
            .unwrap();
        assert_eq!(options.seat_credits[0].row, 0);
        assert_eq!(options.seat_starting_credits(Some(0), Some("Host")), 9050);
        assert_eq!(options.seat_starting_credits(Some(3), None), 10950);
        // Someone else seated there later gets the room's.
        assert_eq!(options.seat_starting_credits(Some(0), Some("Guest")), 10000);
        assert_eq!(options.seat_starting_credits(Some(3), Some("Guest")), 10000);
        assert_eq!(options.seat_starting_credits(Some(1), None), 10000);
        assert_eq!(options.seat_starting_credits(None, Some("Host")), 10000);
        let sent = serde_json::to_value(&options).unwrap();
        assert_eq!(
            sent["seat_credits"],
            serde_json::json!([
                {"row": 0, "player": "Host", "credits": 9050},
                {"row": 3, "credits": 10950}
            ])
        );
        assert_eq!(
            serde_json::from_value::<SkirmishLaunchOptions>(sent.clone()).unwrap(),
            options
        );
        for bad in [
            serde_json::json!([{"row": 0, "credits": 1}, {"row": 0, "credits": 2}]),
            serde_json::json!([{"row": 120, "credits": 1}]),
            serde_json::json!([{"row": 1, "credits": -1}]),
            serde_json::json!([{"row": 1, "credits": MAX_SEAT_CREDITS + 1}]),
            serde_json::json!([{"row": 1, "player": "", "credits": 1}]),
        ] {
            let mut sent = sent.clone();
            sent["seat_credits"] = bad;
            assert!(serde_json::from_value::<SkirmishLaunchOptions>(sent).is_err());
        }
    }

    /// A room does not carry the Superweapons page: the lobby takes only
    /// the room rules it knows, so a host's rows stay out of what the room
    /// sends and plays, and its Superweapon Limit goes as before.
    #[test]
    fn a_room_does_not_carry_the_superweapons_page() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_superweapon_limit_for("NukeSpecial", 0);
        own.set_superweapon_limit_for("IronCurtainSpecial", 4);
        let shared = HostRules::from_own(&own);
        assert!(shared.is_empty());
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({})
        );
        assert!(
            shared
                .personal_rules()
                .unwrap()
                .superweapon_limits()
                .is_empty()
        );
        own.set_superweapon_limit(6);
        let shared = HostRules::from_own(&own);
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"superweapon_limit": 6})
        );
        assert!(
            shared
                .personal_rules()
                .unwrap()
                .superweapon_limits()
                .is_empty()
        );
    }
    /// A room sends its host's Superweapon Limit as the number, and a guest
    /// plays one past the slider's end at the most it allows.
    #[test]
    fn a_room_carries_its_hosts_superweapon_limit_as_a_number() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_superweapon_limit(7);
        let shared = HostRules::from_own(&own);
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"superweapon_limit": 7})
        );
        assert_eq!(shared.personal_rules().unwrap().superweapon_limit(), 7);
        let past_the_end = HostRules {
            superweapon_limit: 200,
            ..HostRules::default()
        };
        let played = past_the_end.personal_rules().unwrap();
        assert_eq!(
            played.superweapon_limit(),
            crate::rules::personal_rules::SUPERWEAPON_LIMIT_MAX
        );
    }

    #[test]
    fn pathfinding_is_a_room_choice_independent_of_previous_skirmishes() {
        let mut own = PersonalRules::default();
        own.set_retail_pathfinding(true);
        let mut room = HostRules::from_own(&own);
        assert!(room.is_empty());
        assert!(!room.personal_rules().unwrap().retail_pathfinding());
        assert_eq!(room.personal_rules().unwrap(), PersonalRules::for_room(false));
        assert_eq!(serde_json::to_value(&room).unwrap(), serde_json::json!({}));
        room.retail_pathfinding = true;
        assert!(!room.is_empty());
        let wire = serde_json::to_value(&room).unwrap();
        assert_eq!(wire, serde_json::json!({"retail_pathfinding": true}));
        let received: HostRules = serde_json::from_value(wire).unwrap();
        assert!(received.personal_rules().unwrap().retail_pathfinding());
    }

    /// A room carries its host's Fix Original Gameplay Bugs and every player
    /// plays it, digesting as the host does; a room from before the setting
    /// reads as off.
    #[test]
    fn a_room_carries_its_hosts_fix_original_bugs() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_fix_original_bugs(true);
        let shared = HostRules::from_own(&own);
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"fix_original_bugs": true})
        );
        let played = shared.personal_rules().unwrap();
        assert!(played.fix_original_bugs());
        assert_eq!(played.compatibility_crc(), own.compatibility_crc());
        assert_ne!(
            played.compatibility_crc(),
            crate::rules::personal_rules::PersonalRules::default().compatibility_crc()
        );
        let older: HostRules =
            serde_json::from_value(serde_json::json!({"terrain_deformation": true})).unwrap();
        assert!(!older.personal_rules().unwrap().fix_original_bugs());
    }

    #[test]
    fn a_room_carries_its_hosts_unit_rebalance() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_unit_rebalance(true);
        let shared = HostRules::from_own(&own);
        assert!(!shared.is_empty());
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"unit_rebalance": true})
        );
        let played = shared.personal_rules().unwrap();
        assert!(played.unit_rebalance());
        assert_eq!(played.compatibility_crc(), own.compatibility_crc());
        assert_ne!(
            played.compatibility_crc(),
            crate::rules::personal_rules::PersonalRules::default().compatibility_crc()
        );
        let older: HostRules =
            serde_json::from_value(serde_json::json!({"terrain_deformation": true})).unwrap();
        assert!(!older.personal_rules().unwrap().unit_rebalance());
    }

    /// A room opens without its host's skirmish Dropships and plays the box
    /// the host ticks there.
    #[test]
    fn a_room_plays_dropships_only_when_its_host_ticks_them_there() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_dropship_loadout(true);
        let mut shared = HostRules::from_own(&own);
        assert!(shared.is_empty());
        assert!(!shared.personal_rules().unwrap().dropship_loadout());
        shared.dropship_loadout = true;
        assert!(!shared.is_empty());
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"dropship_loadout": true})
        );
        let read: HostRules =
            serde_json::from_value(serde_json::to_value(&shared).unwrap()).unwrap();
        let played = read.personal_rules().unwrap();
        assert!(played.dropship_loadout());
        assert_eq!(played.compatibility_crc(), own.compatibility_crc());
        let older: HostRules =
            serde_json::from_value(serde_json::json!({"unit_rebalance": true})).unwrap();
        assert!(!older.personal_rules().unwrap().dropship_loadout());
    }

    /// The per-factory queues are offline only: a room built from its host's
    /// own rules leaves them out, so every player's match plays stock
    /// factories.
    #[test]
    fn a_room_leaves_out_its_hosts_per_factory_queues() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_per_factory_queues(true);
        let shared = HostRules::from_own(&own);
        assert!(shared.is_empty());
        assert!(!shared.personal_rules().unwrap().per_factory_queues());
    }

    #[test]
    fn a_room_leaves_out_its_hosts_production_queue_limit() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_production_queue_limit(1000);
        let shared = HostRules::from_own(&own);
        assert!(shared.is_empty());
        assert_eq!(
            shared.personal_rules().unwrap().production_queue_limit(),
            None
        );
        own.set_building_production_queue(true);
        let played = HostRules::from_own(&own).personal_rules().unwrap();
        assert!(played.building_production_queue());
        assert_eq!(played.production_queue_limit(), None);
    }

    #[test]
    fn ordered_humans_observers_and_ai_match_executed_native_assignments() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/lan_lobby.json",
        ))
        .unwrap();
        for case in corpus["assignments"]
            .as_array()
            .expect("native assignment corpus")
        {
            let mut session = random_test_session();
            session.humans = case["initial"]["humans"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    let country = row[0].as_i64().unwrap();
                    let side_ex = row[1].as_i64().unwrap();
                    SkirmishHumanSlot {
                        raw_slot_index: Some(index as u8),
                        name: format!("Human{index}"),
                        role: crate::skirmish_launch::LaunchHumanRole::from_observer(
                            country == -3 || side_ex == -3,
                        ),
                        slot: SkirmishLocalSlot {
                            country: LaunchCountry::from_country_index(country.max(0) as u32),
                            country_random: side_ex == -2,
                            color_index: row[2].as_i64().unwrap().max(0) as u8,
                            color_random: row[3].as_i64().unwrap() == -2,
                            start_position: LaunchStartPosition::Auto,
                            team: LaunchTeam::None,
                        },
                    }
                })
                .collect();
            session.local_player_index = session.humans.len() - 1;
            session.opponents = case["active_ai_slots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|raw| {
                    let index = raw.as_u64().unwrap() as usize;
                    let row = &case["initial"]["ai"][index];
                    SkirmishAiSlot {
                        raw_slot_index: index as u8,
                        country: LaunchCountry::from_country_index(
                            row[0].as_i64().unwrap().max(0) as u32
                        ),
                        country_random: row[0].as_i64().unwrap() == -2,
                        color_index: row[1].as_i64().unwrap().max(0) as u8,
                        color_random: row[1].as_i64().unwrap() == -2,
                        start_position: LaunchStartPosition::Auto,
                        team: LaunchTeam::None,
                        difficulty: AiDifficulty::Easy,
                    }
                })
                .collect();
            let mut rng = SimRng::from_native_state_hex_for_test(
                case["initial"]["rng_hex"].as_str().unwrap(),
            );
            let resolved = session.resolve_shell_random_assignments(&mut rng);
            for (index, human) in resolved.humans.iter().enumerate() {
                let row = &case["result"]["humans"][index];
                // Native keeps country-3 until CreateHouses687F2D normalizes
                // observer country0. The typed launch keeps this valid country
                // and the independent canonical observer bit together.
                assert_eq!(
                    human.slot.country,
                    LaunchCountry::from_country_index(row[0].as_i64().unwrap().max(0) as u32),
                    "{} human{index}",
                    case["name"]
                );
                assert_eq!(human.slot.color_index, row[2].as_u64().unwrap() as u8);
                assert!(!human.slot.country_random && !human.slot.color_random);
            }
            for ai in &resolved.opponents {
                let row = &case["result"]["ai"][usize::from(ai.raw_slot_index)];
                assert_eq!(
                    ai.country,
                    LaunchCountry::from_country_index(row[0].as_u64().unwrap() as u32)
                );
                assert_eq!(ai.color_index, row[1].as_u64().unwrap() as u8);
            }
            assert_eq!(
                rng.native_state_hex(),
                case["result"]["rng_hex"].as_str().unwrap(),
                "{} full stream state",
                case["name"]
            );
        }
    }

    #[test]
    fn declared_ai_count_survives_partial_mode_effect_independently_of_constructed_rows() {
        let mut session = random_test_session();
        session.ai_player_count = 5;
        assert_eq!(session.required_start_count(), 6);
        assert_eq!(session.pre_fill_house_roster().created_house_count(), 5);
        assert!(session.house_roster_is_consistent());
        let restored: SkirmishLaunchSession =
            serde_json::from_value(serde_json::to_value(&session).unwrap()).unwrap();
        assert_eq!(restored.ai_player_count, 5);
        assert_eq!(restored.opponents.len(), 2);
    }

    #[test]
    fn catalog_mode_class_survives_custom_filename_and_legacy_unknown_mode_is_rejected() {
        let mut mode = random_test_session().mode;
        mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        mode.id = 77;
        mode.override_file = "custom.ini".into();
        let mut value = serde_json::to_value(&mode).unwrap();
        assert_eq!(
            serde_json::from_value::<SkirmishLaunchMode>(value.clone()).unwrap(),
            mode
        );
        value.as_object_mut().unwrap().remove("class");
        assert!(serde_json::from_value::<SkirmishLaunchMode>(value).is_err());
    }

    #[test]
    fn legacy_launch_deserializes_once_and_serializes_only_canonical_humans() {
        let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let session: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        assert_eq!(session.humans.len(), 1);
        assert_eq!(session.local_player_index, 0);
        assert_eq!(session.local_player().name, "Player");
        let canonical = serde_json::to_value(&session).unwrap();
        assert!(canonical.get("local").is_none());
        assert!(canonical.get("player_name").is_none());
        assert_eq!(
            serde_json::from_value::<SkirmishLaunchSession>(canonical.clone()).unwrap(),
            session
        );
        let mut competing = canonical;
        competing["player_name"] = "Other".into();
        assert!(serde_json::from_value::<SkirmishLaunchSession>(competing).is_err());
    }

    #[test]
    fn from_game_options_carries_non_widget_fields_to_the_match() {
        // The launch base is the path by which parsed-INI fields the setup
        // dialog does not expose (tech level, bases, shroud, …) reach the
        // launched match. Build a base from modded options and confirm those
        // fields survive the round-trip through to_game_options.
        let parsed = GameOptions {
            tech_level: 3,
            bases: false,
            shroud: false,
            tiberium_grows: false,
            harvester_truce: true,
            multi_engineer: true,
            bridges_destroyable: false,
            ally_change_allowed: false,
            fog_of_war: true,
            ai_difficulty: 2,
            ..Default::default()
        };

        let base = SkirmishLaunchOptions::from_game_options(&parsed);
        let launched = base.to_game_options(2);

        assert_eq!(launched.tech_level, 3);
        assert!(!launched.bases);
        assert!(!launched.shroud);
        assert!(!launched.tiberium_grows);
        assert!(launched.harvester_truce);
        assert!(launched.multi_engineer);
        assert!(!launched.bridges_destroyable);
        assert!(!launched.ally_change_allowed);
        assert!(launched.fog_of_war);
        // The global/default difficulty remains rules-owned; individual AI
        // rows are copied to HouseState during launch population.
        assert_eq!(launched.ai_players, 2);
        assert_eq!(launched.ai_difficulty, 2);
    }

    fn random_test_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode {
                class: crate::skirmish_modes::MpModeClass::Battle,
                id: 1,
                ui_name_key: "GUI:Battle".to_string(),
                tooltip_key: "STT:ModeBattle".to_string(),
                override_file: "MPBattleMD.ini".to_string(),
                map_filter: "standard".to_string(),
                random_maps_allowed: true,
                allies_allowed: true,
                must_ally: false,
            },
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: true,
                    color_index: 0,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![
                SkirmishAiSlot {
                    raw_slot_index: 1,
                    country: LaunchCountry::Russia,
                    country_random: true,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                },
                SkirmishAiSlot {
                    raw_slot_index: 2,
                    country: LaunchCountry::Cuba,
                    country_random: false,
                    color_index: 2,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                },
            ],
            SkirmishLaunchOptions::default(),
        )
    }

    #[test]
    fn vera_seat_has_its_own_launch_identity_and_a_native_hard_handicap() {
        let mut session = random_test_session();
        session.opponents[0].difficulty = AiDifficulty::Hard;
        session.opponents[1].difficulty = AiDifficulty::Vera;
        let json = serde_json::to_value(&session).unwrap();
        assert_eq!(json["opponents"][0]["difficulty"], "Hard");
        assert_eq!(json["opponents"][1]["difficulty"], "Vera");
        let restored: SkirmishLaunchSession = serde_json::from_value(json).unwrap();
        assert_eq!(restored.opponents, session.opponents);
        assert_eq!(AiDifficulty::Vera.as_i32(), AiDifficulty::Hard.as_i32());
        for (code, ai) in [
            AiDifficulty::Hard,
            AiDifficulty::Normal,
            AiDifficulty::Easy,
            AiDifficulty::Vera,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(ai.seat_code(), code as i32);
            assert_eq!(AiDifficulty::from_seat_code(code as i32), Some(ai));
        }
    }

    #[test]
    fn legacy_observer_input_converts_to_role_without_a_second_observer_authority() {
        let mut value = serde_json::to_value(&random_test_session().humans[0]).unwrap();
        value.as_object_mut().unwrap().remove("role");
        value["observer"] = serde_json::json!(true);
        let observer: SkirmishHumanSlot = serde_json::from_value(value.clone()).unwrap();
        assert!(observer.is_observer());
        assert_eq!(observer.role.native_value(), -1);
        let serialized = serde_json::to_value(&observer).unwrap();
        assert!(serialized.get("observer").is_none());
        value["role"] = serde_json::json!({"Player":{"group":2}});
        assert!(serde_json::from_value::<SkirmishHumanSlot>(value.clone()).is_err());
        value.as_object_mut().unwrap().remove("observer");
        let mut player: SkirmishHumanSlot = serde_json::from_value(value).unwrap();
        player.set_observer(false);
        assert_eq!(player.role.native_value(), 2);
        player.set_observer(true);
        player.set_observer(false);
        assert_eq!(player.role.native_value(), 0);
    }

    #[test]
    fn stock_random_ai_draws_only_from_the_active_edition() {
        let mut session = random_test_session();
        session.humans[0].slot.country_random = false;
        session.opponents.truncate(1);
        let resolve_country = |ra2| {
            crate::util::ra2_launch::set_override(ra2);
            let resolved = session.resolve_shell_random_assignments(&mut SimRng::new(5));
            crate::util::ra2_launch::clear_override();
            assert_eq!(resolved.opponents.len(), 1);
            assert!(!resolved.opponents[0].country_random);
            resolved.opponents[0].country
        };

        // Seed 5 draws stock country index 9 in YR. Original RA2 rejects
        // that index and takes the next eligible draw from the same stream.
        assert_eq!(resolve_country(true), LaunchCountry::Libya);
        assert_eq!(resolve_country(false), LaunchCountry::Yuri);
    }

    #[test]
    fn shell_random_assignments_are_deterministic_for_a_seed() {
        let session = random_test_session();
        let mut rng_a = SimRng::new(0xC0FFEE);
        let mut rng_b = SimRng::new(0xC0FFEE);

        let first = session.resolve_shell_random_assignments(&mut rng_a);
        let second = session.resolve_shell_random_assignments(&mut rng_b);

        assert_eq!(first, second, "same seed must yield the same assignment");
        assert!(!first.local_slot().country_random);
        assert!(!first.opponents[0].country_random);
    }

    fn thirty_random_colour_humans() -> SkirmishLaunchSession {
        let mut session = random_test_session();
        let template = session.local_player().clone();
        session.humans = (0..30)
            .map(|row| {
                let mut human = template.clone();
                human.name = format!("Player{row}");
                human.raw_slot_index = Some(row);
                human.slot.color_random = true;
                human.slot.country_random = false;
                human
            })
            .collect();
        session.opponents.clear();
        session.ai_player_count = 0;
        session
    }

    #[test]
    fn thirty_random_human_colours_terminate_with_balanced_deterministic_reuse() {
        let session = thirty_random_colour_humans();
        let a = session.resolve_shell_random_assignments(&mut SimRng::new(42));
        let b = session.resolve_shell_random_assignments(&mut SimRng::new(42));
        assert_eq!(a, b);
        let counts: [usize; 8] = std::array::from_fn(|color| {
            a.humans
                .iter()
                .filter(|human| usize::from(human.slot.color_index) == color)
                .count()
        });
        assert!(counts.iter().all(|count| (3..=4).contains(count)));
        assert!(a.humans.iter().all(|human| !human.slot.color_random));
        assert!(a.house_roster_is_consistent());
    }

    /// Every mode lets players share a start, Cooperative's two partners
    /// too; a player on Random shares none.
    #[test]
    fn shares_start_follows_mode_policy_shared_start_positions() {
        use crate::skirmish_modes::MpModeClass;
        let mut session = random_test_session();
        session.local_slot_mut().start_position = LaunchStartPosition::Position(2);
        let human = session.humans[0].clone();
        for class in [
            MpModeClass::Battle,
            MpModeClass::ManBattle,
            MpModeClass::Siege,
            MpModeClass::Unholy,
            MpModeClass::FreeForAll,
            MpModeClass::Cooperative,
        ] {
            session.mode.class = class;
            assert!(session.shares_start(&human), "{}", class.section());
        }
        session.local_slot_mut().start_position = LaunchStartPosition::Auto;
        assert!(!session.shares_start(&session.humans[0]));
    }

    #[test]
    fn host_rules_carry_crate_and_tiberium_settings_and_stay_backward_compatible() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_crate_maximum(32);
        own.set_crate_minimum(4);
        own.set_crate_regen_minutes(5);
        own.set_tiberium_value_percent(200);
        own.set_tiberium_growth_percent(0);
        let host = HostRules::from_own(&own);
        assert!(!host.is_empty());
        let wire = serde_json::to_value(&host).unwrap();
        assert_eq!(wire["crate_maximum"], 32);
        assert_eq!(wire["crate_minimum"], 4);
        assert_eq!(wire["crate_regen_minutes"], 5);
        assert_eq!(wire["tiberium_value_percent"], 200);
        assert_eq!(wire["tiberium_growth_percent"], 0);
        let decoded: HostRules = serde_json::from_value(wire).unwrap();
        let played = decoded.personal_rules().unwrap();
        assert_eq!(played.crate_maximum(), Some(32));
        assert_eq!(played.crate_minimum(), Some(4));
        assert_eq!(played.crate_regen_minutes(), Some(5));
        assert_eq!(played.tiberium_value_percent(), Some(200));
        assert_eq!(played.tiberium_growth_percent(), Some(0));

        // An older room's JSON has none of the new keys and reads as defaults.
        let old: HostRules = serde_json::from_value(serde_json::json!({
            "terrain_deformation": true
        }))
        .unwrap();
        assert_eq!(old.crate_maximum, None);
        assert_eq!(old.tiberium_growth_percent, None);
        let old_rules = old.personal_rules().unwrap();
        assert_eq!(old_rules.crate_maximum(), None);
        assert_eq!(old_rules.tiberium_value_percent(), None);
    }
}
