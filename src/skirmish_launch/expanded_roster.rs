//! Opt-in checked expanded roster: 1 human + 0..=119 native AI, at most 120 seats.
//!
//! Classic Skirmish/CLI paths keep their legacy `--opponents 0..7` behavior and
//! wire. Only an explicit opt-in reaches this module, which validates every
//! seat before building the real native [`SkirmishLaunchSession`] through
//! [`Self::to_launch_session`]. No HouseManager, AI controller or world is
//! fabricated here: the resulting session is the same stock Battle launch
//! object the offline shell and headless loader consume.
//!
//! Version 1 schema (JSON, `ExpandedRosterV1`):
//!
//! ```json
//! {
//!   "version": 1,
//!   "human": { "seat": "human", "controller": "human", "country": "America", "start": 0 },
//!   "ai": [
//!     { "seat": "ai-1", "controller": "ai", "difficulty": "normal", "country": "Russia", "start": 1 }
//!   ]
//! }
//! ```
//!
//! `country` accepts a stock country name or index 0..=9. `start` must be an
//! explicit waypoint index; the seat starts must be a permutation of
//! `0..seat_count-1`, so a map with the matching authored starts seats every
//! House without native per-start fallback or aliasing. Optional `color`
//! (0..=7) and `team` (0..=14) are checked; defaults reuse retail colours and
//! leave teams unset because 120 distinct colours do not exist.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{
    AiDifficulty, BATTLE_MODE_ID, HOUSE_COLOR_COUNT, LaunchCountry, LaunchHumanRole,
    LaunchStartPosition, LaunchTeam, SKIRMISH_HOUSE_SLOT_COUNT, SKIRMISH_MAX_SLOT_COUNT,
    SKIRMISH_NEUTRAL_HOUSE_COUNT, SKIRMISH_RESERVED_HOUSE_COUNT, SKIRMISH_TEAMS, SkirmishAiSlot,
    SkirmishHumanSlot, SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLaunchSession,
    SkirmishLocalSlot, computer_house_name,
};

/// Schema version this build accepts in `--roster-file`.
pub const EXPANDED_ROSTER_VERSION: u32 = 1;
/// Most player seats: the 120 Skirmish player rows and generic player capacity.
pub const MAX_EXPANDED_SEATS: usize = SKIRMISH_MAX_SLOT_COUNT;
/// Most AI seats: 1 human + 119 AI = 120 total.
pub const MAX_EXPANDED_AI: usize = MAX_EXPANDED_SEATS - 1;
/// Longest seat key, in bytes.
pub const MAX_EXPANDED_SEAT_KEY_BYTES: usize = 64;
/// Largest roster file accepted by the CLI loaders.
pub const MAX_EXPANDED_ROSTER_FILE_BYTES: usize = 256 * 1024;

const STOCK_COUNTRY_NAMES: [&str; 10] = [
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

/// Stock country domain admitted by version 1 (name or 0..=9 registry index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RosterCountry(u16);

impl RosterCountry {
    pub fn from_index(index: u16) -> Result<Self, String> {
        if usize::from(index) < STOCK_COUNTRY_NAMES.len() {
            Ok(Self(index))
        } else {
            Err(format!(
                "country index {index} is outside the stock 0..={} roster",
                STOCK_COUNTRY_NAMES.len() - 1
            ))
        }
    }

    pub fn from_name(name: &str) -> Result<Self, String> {
        STOCK_COUNTRY_NAMES
            .iter()
            .position(|candidate| candidate.eq_ignore_ascii_case(name))
            .map(|index| Self(index as u16))
            .ok_or_else(|| format!("unknown stock country {name:?}"))
    }

    pub const fn index(self) -> u16 {
        self.0
    }

    pub fn launch_country(self) -> LaunchCountry {
        LaunchCountry::ALL[usize::from(self.0)]
    }
}

impl Serialize for RosterCountry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(STOCK_COUNTRY_NAMES[usize::from(self.0)])
    }
}

impl<'de> Deserialize<'de> for RosterCountry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CountryVisitor;

        impl Visitor<'_> for CountryVisitor {
            type Value = RosterCountry;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "a stock country name or integer index 0..={}",
                    STOCK_COUNTRY_NAMES.len() - 1
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                let index = u16::try_from(value).map_err(E::custom)?;
                RosterCountry::from_index(index).map_err(E::custom)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                let index = u16::try_from(value).map_err(|_| {
                    E::custom(format!("country index {value} is outside the stock 0..=9 roster"))
                })?;
                RosterCountry::from_index(index).map_err(E::custom)
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                RosterCountry::from_name(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_any(CountryVisitor)
    }
}

/// AI difficulty accepted in the version 1 file (lowercase or canonical case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RosterDifficulty {
    #[serde(alias = "Easy")]
    Easy,
    #[serde(alias = "Normal")]
    Normal,
    #[serde(alias = "Hard")]
    Hard,
    #[serde(alias = "Vera")]
    Vera,
}

impl From<RosterDifficulty> for AiDifficulty {
    fn from(value: RosterDifficulty) -> Self {
        match value {
            RosterDifficulty::Easy => Self::Easy,
            RosterDifficulty::Normal => Self::Normal,
            RosterDifficulty::Hard => Self::Hard,
            RosterDifficulty::Vera => Self::Vera,
        }
    }
}

/// Controller kind of a seat. Observers, spectating dummies and other
/// controllers are refused in version 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum SeatController {
    Human,
    Ai,
}

/// One seat as written in the version 1 roster file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpandedSeatInput {
    /// Stable unique seat key (ASCII letters, digits, '-', '_' or '.'; 1..=64 bytes).
    pub seat: String,
    pub controller: SeatController,
    /// Required for `controller: "ai"`, forbidden for the human seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<RosterDifficulty>,
    pub country: RosterCountry,
    /// Explicit authored start waypoint index; unique and in `0..seat_count-1`.
    pub start: u16,
    /// Optional retail colour priority 0..=7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// Optional team label 0..=14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
}

/// Version 1 expanded roster document before validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpandedRosterV1 {
    pub version: u32,
    pub human: ExpandedSeatInput,
    #[serde(default)]
    pub ai: Vec<ExpandedSeatInput>,
}

/// Checked seat specification: one game seat mapped to its unique native row
/// and native House identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatSpec {
    pub seat_key: String,
    /// Native Skirmish player row / `raw_slot_index`: human 0, AI i rows i+1.
    pub raw_slot_index: u8,
    /// Index in the native House array: human 0, AI i houses i+1, then the
    /// fixed Neutral/Special tail and six reserved House slots.
    pub native_house_index: u16,
    /// Native House internal key: "Player" or "Computer<n>".
    pub native_house_key: String,
    pub controller: SeatController,
    pub country_index: u16,
    pub difficulty: Option<AiDifficulty>,
    pub start_position: u8,
    pub color_index: u8,
    pub team: Option<u8>,
}

/// Fully checked expanded roster. Construct it through
/// [`ExpandedRosterV1::check`] or [`Self::validate`]; every builder entry
/// revalidates before touching the native launch session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedExpandedRoster {
    pub version: u32,
    pub seats: Vec<SeatSpec>,
}

fn validate_seat_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_EXPANDED_SEAT_KEY_BYTES {
        return Err(format!(
            "seat key {key:?} must be 1..={MAX_EXPANDED_SEAT_KEY_BYTES} bytes"
        ));
    }
    if !key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "seat key {key:?} must use ASCII letters, digits, '-', '_' or '.'"
        ));
    }
    Ok(())
}

fn person_house_key(index: usize) -> String {
    if index == 0 {
        "Player".to_string()
    } else {
        computer_house_name(index - 1)
    }
}

impl ExpandedRosterV1 {
    /// Validate the version 1 document and derive the unique native seat plan.
    pub fn check(self) -> Result<CheckedExpandedRoster, String> {
        if self.version != EXPANDED_ROSTER_VERSION {
            return Err(format!(
                "unsupported expanded roster version {} (this build supports version {EXPANDED_ROSTER_VERSION})",
                self.version
            ));
        }
        if self.ai.len() > MAX_EXPANDED_AI {
            return Err(format!(
                "expanded roster admits at most {MAX_EXPANDED_AI} AI seats ({MAX_EXPANDED_SEATS} seats total with the human seat)"
            ));
        }
        let seat_count = 1usize
            .checked_add(self.ai.len())
            .ok_or_else(|| "expanded roster seat count overflow".to_string())?;
        if seat_count > MAX_EXPANDED_SEATS {
            return Err(format!(
                "expanded roster admits at most {MAX_EXPANDED_SEATS} seats"
            ));
        }
        let total_houses = seat_count
            .checked_add(SKIRMISH_NEUTRAL_HOUSE_COUNT)
            .and_then(|count| count.checked_add(SKIRMISH_RESERVED_HOUSE_COUNT))
            .ok_or_else(|| "expanded roster House count overflow".to_string())?;
        if total_houses > SKIRMISH_HOUSE_SLOT_COUNT {
            return Err(format!(
                "expanded roster seats {seat_count} plus Neutral/Special and {} reserved slots exceed the native {SKIRMISH_HOUSE_SLOT_COUNT}-slot House space",
                SKIRMISH_RESERVED_HOUSE_COUNT
            ));
        }

        let human = &self.human;
        if human.controller != SeatController::Human {
            return Err("human seat controller must be human".to_string());
        }
        if human.difficulty.is_some() {
            return Err("human seat must not carry an AI difficulty".to_string());
        }
        let mut seats = Vec::with_capacity(seat_count);
        seats.push(self.expanded_seat_to_spec(
            human,
            0,
            SeatController::Human,
            None,
            0,
        )?);

        for (index, ai) in self.ai.iter().enumerate() {
            if ai.controller != SeatController::Ai {
                return Err(format!(
                    "AI seat {:?} controller must be ai",
                    ai.seat
                ));
            }
            let difficulty = ai.difficulty.ok_or_else(|| {
                format!("AI seat {:?} requires a difficulty", ai.seat)
            })?;
            let seat_index = index + 1;
            // Default retail palette reuse: human uses 0, AI cycles 1..7.
            let default_color = (index % (HOUSE_COLOR_COUNT - 1)) as u8 + 1;
            seats.push(self.expanded_seat_to_spec(
                ai,
                seat_index,
                SeatController::Ai,
                Some(difficulty.into()),
                default_color,
            )?);
        }
        let roster = CheckedExpandedRoster {
            version: EXPANDED_ROSTER_VERSION,
            seats,
        };
        roster.validate()?;
        Ok(roster)
    }

    fn expanded_seat_to_spec(
        &self,
        seat: &ExpandedSeatInput,
        seat_index: usize,
        controller: SeatController,
        difficulty: Option<AiDifficulty>,
        default_color: u8,
    ) -> Result<SeatSpec, String> {
        let raw_slot_index = u8::try_from(seat_index)
            .map_err(|_| format!("seat row {seat_index} exceeds the native u8 row"))?;
        let native_house_index = u16::try_from(seat_index)
            .map_err(|_| format!("native House index {seat_index} exceeds u16"))?;
        if usize::from(raw_slot_index) >= SKIRMISH_MAX_SLOT_COUNT {
            return Err(format!(
                "seat row {raw_slot_index} is outside the {SKIRMISH_MAX_SLOT_COUNT} native Skirmish rows"
            ));
        }
        if usize::from(seat.start) >= MAX_EXPANDED_SEATS {
            return Err(format!(
                "start {} must be 0..={}",
                seat.start,
                MAX_EXPANDED_SEATS - 1
            ));
        }
        let start_position = u8::try_from(seat.start)
            .map_err(|_| format!("start {} does not fit a waypoint index", seat.start))?;
        let color_index = seat.color.unwrap_or(default_color);
        if usize::from(color_index) >= HOUSE_COLOR_COUNT {
            return Err(format!(
                "color {color_index} must be 0..={} (120 distinct colours do not exist)",
                HOUSE_COLOR_COUNT - 1
            ));
        }
        if let Some(team) = seat.team
            && team >= SKIRMISH_TEAMS
        {
            return Err(format!(
                "team {team} must be 0..={}",
                SKIRMISH_TEAMS - 1
            ));
        }
        validate_seat_key(&seat.seat)?;
        Ok(SeatSpec {
            seat_key: seat.seat.clone(),
            raw_slot_index,
            native_house_index,
            native_house_key: person_house_key(seat_index),
            controller,
            country_index: seat.country.index(),
            difficulty,
            start_position,
            color_index,
            team: seat.team,
        })
    }
}

impl CheckedExpandedRoster {
    pub fn len(&self) -> usize {
        self.seats.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }

    pub fn human(&self) -> Option<&SeatSpec> {
        self.seats.first()
    }

    pub fn ai(&self) -> impl Iterator<Item = &SeatSpec> {
        self.seats.iter().skip(1)
    }

    /// Recheck every structural invariant, including unique seat keys, rows,
    /// native House indices/keys and start positions. Fails closed on any
    /// forged or tampered plan.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != EXPANDED_ROSTER_VERSION {
            return Err(format!(
                "unsupported expanded roster version {} (this build supports version {EXPANDED_ROSTER_VERSION})",
                self.version
            ));
        }
        if self.seats.is_empty() {
            return Err("expanded roster needs one human seat".to_string());
        }
        if self.seats.len() > MAX_EXPANDED_SEATS {
            return Err(format!(
                "expanded roster admits at most {MAX_EXPANDED_SEATS} seats"
            ));
        }
        if self.seats.len() > MAX_EXPANDED_AI + 1 {
            return Err(format!(
                "expanded roster admits at most {MAX_EXPANDED_AI} AI seats"
            ));
        }
        let total_houses = self
            .seats
            .len()
            .checked_add(SKIRMISH_NEUTRAL_HOUSE_COUNT)
            .and_then(|count| count.checked_add(SKIRMISH_RESERVED_HOUSE_COUNT))
            .ok_or_else(|| "expanded roster House count overflow".to_string())?;
        if total_houses > SKIRMISH_HOUSE_SLOT_COUNT {
            return Err(format!(
                "expanded roster seats exceed the native {SKIRMISH_HOUSE_SLOT_COUNT}-slot House space"
            ));
        }

        let mut seat_keys = BTreeSet::new();
        let mut rows = BTreeSet::new();
        let mut houses = BTreeSet::new();
        let mut house_keys = BTreeSet::new();
        let mut starts = BTreeSet::new();
        let expected_human_key = person_house_key(0);
        for (index, seat) in self.seats.iter().enumerate() {
            validate_seat_key(&seat.seat_key)?;
            if !seat_keys.insert(seat.seat_key.to_ascii_lowercase()) {
                return Err(format!("duplicate seat key {:?}", seat.seat_key));
            }
            if usize::from(seat.raw_slot_index) >= SKIRMISH_MAX_SLOT_COUNT {
                return Err(format!(
                    "seat row {} is outside the {SKIRMISH_MAX_SLOT_COUNT} native Skirmish rows",
                    seat.raw_slot_index
                ));
            }
            if !rows.insert(seat.raw_slot_index) {
                return Err(format!(
                    "duplicate native seat row {}",
                    seat.raw_slot_index
                ));
            }
            if usize::from(seat.raw_slot_index) != index {
                return Err(format!(
                    "seat {:?} raw row {} does not match its seat position {index}",
                    seat.seat_key, seat.raw_slot_index
                ));
            }
            if usize::from(seat.native_house_index) > i8::MAX as usize {
                return Err(format!(
                    "native House index {} exceeds the signed command wire range",
                    seat.native_house_index
                ));
            }
            if !houses.insert(seat.native_house_index) {
                return Err(format!(
                    "duplicate native House index {}",
                    seat.native_house_index
                ));
            }
            if usize::from(seat.native_house_index) != index {
                return Err(format!(
                    "seat {:?} native House index {} does not match its position {index}",
                    seat.seat_key, seat.native_house_index
                ));
            }
            let expected_key = person_house_key(index);
            if !house_keys.insert(seat.native_house_key.to_ascii_lowercase()) {
                return Err(format!(
                    "duplicate native House key {:?}",
                    seat.native_house_key
                ));
            }
            if seat.native_house_key != expected_key {
                return Err(format!(
                    "seat {:?} native House key {:?} does not match {:?}",
                    seat.seat_key, seat.native_house_key, expected_key
                ));
            }
            if RosterCountry::from_index(seat.country_index).is_err() {
                return Err(format!(
                    "seat {:?} country index {} is outside the stock 0..=9 roster",
                    seat.seat_key, seat.country_index
                ));
            }
            if usize::from(seat.color_index) >= HOUSE_COLOR_COUNT {
                return Err(format!(
                    "seat {:?} color {} must be 0..={}",
                    seat.seat_key,
                    seat.color_index,
                    HOUSE_COLOR_COUNT - 1
                ));
            }
            if let Some(team) = seat.team
                && team >= SKIRMISH_TEAMS
            {
                return Err(format!(
                    "seat {:?} team {team} must be 0..={}",
                    seat.seat_key,
                    SKIRMISH_TEAMS - 1
                ));
            }
            if usize::from(seat.start_position) >= self.seats.len() {
                return Err(format!(
                    "seat {:?} start {} is outside 0..={}; start positions must cover 0..seats-1",
                    seat.seat_key,
                    seat.start_position,
                    self.seats.len() - 1
                ));
            }
            if !starts.insert(seat.start_position) {
                return Err(format!(
                    "duplicate start position {}",
                    seat.start_position
                ));
            }
            match (index, seat.controller, seat.difficulty) {
                (0, SeatController::Human, None) => {
                    if seat.native_house_key != expected_human_key {
                        return Err("human seat must own the Player House".to_string());
                    }
                }
                (0, _, _) => {
                    return Err(
                        "human seat must be controller human without an AI difficulty".to_string(),
                    );
                }
                (_, SeatController::Human, _) => {
                    return Err(format!(
                        "seat {:?} is AI but declares the human controller",
                        seat.seat_key
                    ));
                }
                (_, SeatController::Ai, None) => {
                    return Err(format!(
                        "AI seat {:?} is missing its native AI difficulty",
                        seat.seat_key
                    ));
                }
                (_, SeatController::Ai, Some(_)) => {}
            }
        }
        Ok(())
    }

    /// Build the real native Battle launch session for this checked roster.
    ///
    /// The human is native row 0 / House 0; AI seat i is native row i+1 and
    /// House i+1 with the requested stock country, difficulty, start, colour
    /// and team. AI seats stay controlled by the engine's native AI profile
    /// (Original for Easy/Normal/Hard, Adaptive for Vera) with no bot/mod-AI
    /// substitution.
    pub fn to_launch_session(
        &self,
        selected_map_file: &str,
    ) -> Result<SkirmishLaunchSession, String> {
        self.validate()?;
        if selected_map_file.trim().is_empty() {
            return Err("expanded roster launch needs a non-empty map name".to_string());
        }
        let human = &self.seats[0];
        let human_slot = SkirmishHumanSlot {
            raw_slot_index: Some(human.raw_slot_index),
            name: "Player".to_string(),
            slot: SkirmishLocalSlot {
                country: RosterCountry::from_index(human.country_index)?.launch_country(),
                country_random: false,
                color_index: human.color_index,
                color_random: false,
                start_position: LaunchStartPosition::Position(human.start_position),
                team: human.team.map(LaunchTeam::Team).unwrap_or(LaunchTeam::None),
            },
            role: LaunchHumanRole::from_observer(false),
        };
        let opponents = self
            .seats
            .iter()
            .skip(1)
            .map(|seat| {
                let difficulty = seat.difficulty.ok_or_else(|| {
                    format!("AI seat {:?} is missing its native AI difficulty", seat.seat_key)
                })?;
                if seat.controller != SeatController::Ai {
                    return Err(format!(
                        "seat {:?} is not an AI seat",
                        seat.seat_key
                    ));
                }
                Ok(SkirmishAiSlot {
                    raw_slot_index: seat.raw_slot_index,
                    country: RosterCountry::from_index(seat.country_index)?.launch_country(),
                    country_random: false,
                    color_index: seat.color_index,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(seat.start_position),
                    team: seat.team.map(LaunchTeam::Team).unwrap_or(LaunchTeam::None),
                    difficulty,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mode = SkirmishLaunchMode::stock(BATTLE_MODE_ID)
            .ok_or_else(|| "stock Battle launch mode is missing".to_string())?;
        let launch = SkirmishLaunchSession::from_rows(
            mode,
            Some(selected_map_file.to_string()),
            vec![human_slot],
            0,
            opponents,
            SkirmishLaunchOptions::default(),
        );
        // Defense in depth: the actual native constructor rows must agree with
        // the checked seat plan, including the fixed House tail.
        let roster = launch.pre_fill_house_roster();
        let expected_houses = self
            .seats
            .len()
            .checked_add(SKIRMISH_NEUTRAL_HOUSE_COUNT)
            .ok_or_else(|| "expanded roster House count overflow".to_string())?;
        if roster.created_house_count() != expected_houses {
            return Err(format!(
                "native launch built {} Houses, expected {expected_houses}",
                roster.created_house_count()
            ));
        }
        let expected_starts = self.seats.len();
        if roster.required_start_count(launch.ai_player_count) != expected_starts {
            return Err(format!(
                "native launch requires {} starts, expected {expected_starts}",
                roster.required_start_count(launch.ai_player_count)
            ));
        }
        if launch.humans.len() != 1
            || launch.opponents.len() != self.seats.len() - 1
            || launch.ai_player_count != launch.opponents.len() as i32
        {
            return Err("native launch roster does not match the checked seats".to_string());
        }
        Ok(launch)
    }
}

/// Build the native launch session from a checked expanded roster.
pub fn battle_session_from_checked_roster(
    selected_map_file: &str,
    roster: &CheckedExpandedRoster,
) -> Result<SkirmishLaunchSession, String> {
    roster.to_launch_session(selected_map_file)
}

#[cfg(all(test, tests_skirmish_launch))]
mod tests {
    use super::*;
    use crate::rules::vera_ai::AiProfile;

    fn seat_json(seat: &str, controller: &str, difficulty: Option<&str>, country: serde_json::Value, start: u16) -> serde_json::Value {
        let mut value = serde_json::json!({
            "seat": seat,
            "controller": controller,
            "country": country,
            "start": start,
        });
        if let Some(difficulty) = difficulty {
            value["difficulty"] = serde_json::Value::String(difficulty.to_string());
        }
        value
    }

    fn roster_json(ai_count: usize) -> String {
        let difficulties = ["easy", "normal", "hard", "vera"];
        let ai: Vec<_> = (0..ai_count)
            .map(|index| {
                seat_json(
                    &format!("ai-{}", index + 1),
                    "ai",
                    Some(difficulties[index % difficulties.len()]),
                    serde_json::json!((index % 10) as u16),
                    (index + 1) as u16,
                )
            })
            .collect();
        serde_json::json!({
            "version": 1,
            "human": seat_json("human", "human", None, serde_json::json!("America"), 0),
            "ai": ai,
        })
        .to_string()
    }

    fn checked(ai_count: usize) -> CheckedExpandedRoster {
        serde_json::from_str::<ExpandedRosterV1>(&roster_json(ai_count))
            .expect("valid roster schema")
            .check()
            .expect("checked roster")
    }

    #[test]
    fn checked_expanded_roster_builds_the_real_native_launch_for_120_seats() {
        let roster = checked(119);
        assert_eq!(roster.len(), 120);
        assert_eq!(roster.ai().count(), 119);
        let human = roster.human().unwrap();
        assert_eq!((human.seat_key.as_str(), human.raw_slot_index, human.native_house_index),
            ("human", 0, 0));
        assert_eq!(human.native_house_key, "Player");
        assert_eq!(human.controller, SeatController::Human);
        assert_eq!(human.country_index, 0);
        assert_eq!(human.start_position, 0);
        assert_eq!(human.color_index, 0);
        let last = roster.seats.last().unwrap();
        assert_eq!(last.seat_key, "ai-119");
        assert_eq!(last.raw_slot_index, 119);
        assert_eq!(last.native_house_index, 119);
        assert_eq!(last.native_house_key, "Computer119");
        assert_eq!(last.start_position, 119);
        assert_eq!(last.country_index, 8);
        assert_eq!(last.difficulty, Some(AiDifficulty::Hard));
        assert_eq!(120 + 2 + 6, SKIRMISH_HOUSE_SLOT_COUNT);

        let launch = roster.to_launch_session("wide.map").unwrap();
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.humans[0].raw_slot_index, Some(0));
        assert_eq!(launch.humans[0].slot.start_position, LaunchStartPosition::Position(0));
        assert!(!launch.humans[0].slot.country_random);
        assert!(!launch.humans[0].slot.color_random);
        assert_eq!(launch.local_player_index, 0);
        assert_eq!(launch.opponents.len(), 119);
        assert_eq!(launch.ai_player_count, 119);
        for (index, opponent) in launch.opponents.iter().enumerate() {
            assert_eq!(opponent.raw_slot_index, (index + 1) as u8);
            assert_eq!(opponent.start_position, LaunchStartPosition::Position((index + 1) as u8));
            assert_eq!(opponent.country.raw_index(), (index % 10) as u16);
            assert_eq!(opponent.country_random, false);
            assert_eq!(opponent.color_random, false);
            assert_eq!(opponent.color_index, (index % 7) as u8 + 1);
            let expected_difficulty = [
                AiDifficulty::Easy,
                AiDifficulty::Normal,
                AiDifficulty::Hard,
                AiDifficulty::Vera,
            ][index % 4];
            assert_eq!(opponent.difficulty, expected_difficulty);
            assert_eq!(opponent.team, LaunchTeam::None);
        }
        // Real native AI profiles, not a dummy controller.
        assert_eq!(launch.computer_profile(&launch.opponents[0]), AiProfile::Original);
        assert_eq!(launch.computer_profile(&launch.opponents[2]), AiProfile::Original);
        assert_eq!(launch.computer_profile(&launch.opponents[3]), AiProfile::Adaptive);
        let houses = launch.pre_fill_house_roster();
        assert_eq!(houses.created_house_count(), 1 + 119 + 2);
        assert_eq!(houses.nonobserver_human_count(), 1);
        assert_eq!(houses.required_start_count(launch.ai_player_count), 120);
        assert_eq!(houses.ai_slots().len(), 120);
        assert!(houses.ai_slots().iter().filter(|slot| slot.valid).count() == 119);
        assert!(launch.house_roster_is_consistent());
    }

    #[test]
    fn checked_expanded_roster_admits_the_seat_ladder_and_zero_ai() {
        for total in [1usize, 2, 8, 16, 32, 64, 120] {
            let roster = checked(total - 1);
            assert_eq!(roster.len(), total);
            let launch = roster.to_launch_session("ladder.map").unwrap();
            assert_eq!(launch.opponents.len(), total - 1);
            assert_eq!(launch.ai_player_count, (total - 1) as i32);
            assert_eq!(launch.pre_fill_house_roster().created_house_count(), total + 2);
            assert_eq!(launch.required_start_count(), total);
        }
        let empty_ai = checked(0);
        let launch = empty_ai.to_launch_session("solo.map").unwrap();
        assert!(launch.opponents.is_empty());
        assert_eq!(launch.ai_player_count, 0);
        assert_eq!(launch.pre_fill_house_roster().created_house_count(), 3);
        assert_eq!(launch.required_start_count(), 1);
    }

    #[test]
    fn checked_roster_rejects_duplicate_keys_rows_houses_and_starts() {
        // Duplicate JSON seat keys.
        let json = roster_json(2).replace("\"ai-2\"", "\"ai-1\"");
        let error = serde_json::from_str::<ExpandedRosterV1>(&json)
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("duplicate seat key"), "{error}");

        // Duplicate start positions.
        let json = roster_json(2).replace("\"start\":2", "\"start\":1");
        let error = serde_json::from_str::<ExpandedRosterV1>(&json)
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("duplicate start position"), "{error}");

        // A forged plan with duplicate native House index/key is refused.
        let mut tampered = checked(2);
        tampered.seats[1].native_house_index = 0;
        assert!(tampered.validate().unwrap_err().contains("duplicate native House index"));
        assert!(tampered.to_launch_session("x.map").is_err());

        let mut tampered = checked(2);
        tampered.seats[1].native_house_key = "Player".into();
        assert!(tampered.validate().unwrap_err().contains("duplicate native House key"));

        let mut tampered = checked(2);
        tampered.seats[1].raw_slot_index = 0;
        let error = tampered.validate().unwrap_err();
        assert!(error.contains("raw row") || error.contains("duplicate native seat row"), "{error}");
    }

    #[test]
    fn checked_roster_rejects_over_120_seats_and_bad_seat_fields() {
        let error = serde_json::from_str::<ExpandedRosterV1>(&roster_json(120))
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("at most 119 AI seats"), "{error}");

        for country in [serde_json::json!("Atlantis"), serde_json::json!(10), serde_json::json!(65535)] {
            let json = serde_json::json!({
                "version": 1,
                "human": seat_json("human", "human", None, serde_json::json!("America"), 0),
                "ai": [seat_json("ai-1", "ai", Some("normal"), country, 1)],
            }).to_string();
            assert!(serde_json::from_str::<ExpandedRosterV1>(&json).is_err(), "{json}");
        }

        for bad_start in [serde_json::json!(120), serde_json::json!(256), serde_json::json!("1")] {
            let json = serde_json::json!({
                "version": 1,
                "human": seat_json("human", "human", None, serde_json::json!("America"), 0),
                "ai": [seat_json("ai-1", "ai", Some("normal"), serde_json::json!(8), 1)],
            });
            let mut json = json;
            json["ai"][0]["start"] = bad_start;
            let rejected = match serde_json::from_str::<ExpandedRosterV1>(&json.to_string()) {
                Ok(document) => document.check().is_err(),
                Err(_) => true,
            };
            assert!(rejected, "{json}");
        }

        // Start beyond the roster size would make native start assignment ignore it.
        let json = serde_json::json!({
            "version": 1,
            "human": seat_json("human", "human", None, serde_json::json!("America"), 0),
            "ai": [seat_json("ai-1", "ai", Some("normal"), serde_json::json!(8), 5)],
        }).to_string();
        let error = serde_json::from_str::<ExpandedRosterV1>(&json)
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("start"), "{error}");

        // Observers/dummies/bots and malformed controllers are refused.
        let mut document: serde_json::Value = serde_json::from_str(&roster_json(1)).unwrap();
        document["ai"][0]["controller"] = serde_json::json!("observer");
        assert!(serde_json::from_str::<ExpandedRosterV1>(&document.to_string()).is_err());
        document["ai"][0]["controller"] = serde_json::json!("human");
        assert!(serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .is_err());

        // Missing / forbidden / unknown difficulty.
        let mut document: serde_json::Value = serde_json::from_str(&roster_json(1)).unwrap();
        document["ai"][0].as_object_mut().unwrap().remove("difficulty");
        let error = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("requires a difficulty"), "{error}");
        document["ai"][0]["difficulty"] = serde_json::json!("normal");
        document["human"]["difficulty"] = serde_json::json!("normal");
        let error = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("human seat"), "{error}");
        let json = roster_json(1).replace("\"easy\"", "\"brutal\"");
        assert!(serde_json::from_str::<ExpandedRosterV1>(&json).is_err());

        // Colour/team domains and key syntax.
        let mut document: serde_json::Value = serde_json::from_str(&roster_json(1)).unwrap();
        document["human"]["color"] = serde_json::json!(8);
        let error = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("color"), "{error}");
        document["human"]["color"] = serde_json::json!(0);
        document["human"]["team"] = serde_json::json!(15);
        let error = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("team"), "{error}");
        document["human"]["team"] = serde_json::Value::Null;
        document["human"]["seat"] = serde_json::json!("bad key");
        let error = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("seat key"), "{error}");

        // Version and unknown fields fail closed.
        let json = roster_json(1).replace("\"version\":1", "\"version\":2");
        let error = serde_json::from_str::<ExpandedRosterV1>(&json)
            .unwrap()
            .check()
            .unwrap_err();
        assert!(error.contains("unsupported expanded roster version"), "{error}");
        let json = roster_json(1).replace("\"version\":1", "\"version\":1,\"extra\":true");
        assert!(serde_json::from_str::<ExpandedRosterV1>(&json).is_err());
    }

    #[test]
    fn checked_roster_honours_explicit_colour_and_team_fields() {
        let mut document: serde_json::Value = serde_json::from_str(&roster_json(2)).unwrap();
        document["human"]["color"] = serde_json::json!(3);
        document["human"]["team"] = serde_json::json!(2);
        document["ai"][0]["color"] = serde_json::json!(4);
        document["ai"][0]["team"] = serde_json::json!(2);
        document["ai"][1]["color"] = serde_json::json!(5);
        document["ai"][1]["team"] = serde_json::json!(14);
        let roster = serde_json::from_str::<ExpandedRosterV1>(&document.to_string())
            .unwrap()
            .check()
            .unwrap();
        let launch = roster.to_launch_session("teams.map").unwrap();
        assert_eq!(launch.humans[0].slot.color_index, 3);
        assert_eq!(launch.humans[0].slot.team, LaunchTeam::Team(2));
        assert_eq!(launch.opponents[0].color_index, 4);
        assert_eq!(launch.opponents[0].team, LaunchTeam::Team(2));
        assert_eq!(launch.opponents[1].team, LaunchTeam::Team(14));
    }

    #[test]
    fn legacy_battle_session_is_unchanged() {
        use super::super::{AiDifficulty, LaunchCountry, battle_session};
        let pairs: Vec<_> = (0..7)
            .map(|index| (LaunchCountry::ALL[index], AiDifficulty::Normal))
            .collect();
        let launch = battle_session("legacy.map", &pairs);
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.humans[0].raw_slot_index, Some(0));
        assert_eq!(launch.humans[0].slot.start_position, LaunchStartPosition::Auto);
        assert_eq!(launch.opponents.len(), 7);
        for (index, opponent) in launch.opponents.iter().enumerate() {
            assert_eq!(opponent.raw_slot_index, (index + 1) as u8);
            assert_eq!(opponent.color_index, (index + 1) as u8);
            assert_eq!(opponent.start_position, LaunchStartPosition::Auto);
        }
        assert_eq!(launch.ai_player_count, 7);
        // Legacy helper keeps its historical eight-row constructor floor.
        assert_eq!(launch.pre_fill_house_roster().ai_slots().len(), 8);
        assert_eq!(launch.pre_fill_house_roster().created_house_count(), 1 + 7 + 2);
    }
}
