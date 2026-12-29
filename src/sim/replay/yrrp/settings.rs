//! The match settings in a recording's `spawn.ini`.
//!
//! An absent key means the client's own default, which is the one
//! `-SPAWN` launches use too (docs/en/spawn.md).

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

use super::{RecordingError, Result};
use crate::rules::ini_parser::{IniFile, IniSection};

const MAX_PLAYERS: usize = 8;

/// A person in the match. A negative or absent country or start leaves the
/// choice to the game and reads as `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedPlayer {
    pub name: String,
    pub country: Option<u8>,
    pub color: u8,
    pub start: Option<u8>,
    /// The recording was made on this player's computer.
    pub recorder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedSettings {
    /// In the order of their houses: an order's house is a position here.
    pub players: Vec<RecordedPlayer>,
    /// The mode as the lobby wrote it: a name or a number.
    pub game_mode: String,
    pub map_name: String,
    /// The client's package version, for display only: the libraries it ran
    /// decide the rules.
    pub client_version: String,
    /// The CnCNet client's Red Alert 2 rules, played by the YR program.
    pub ra2_mode: bool,
    /// Nonzero in ranked matches. A player who leaves one drops at once.
    pub tournament: i32,
    pub credits: i32,
    pub unit_count: i32,
    pub tech_level: i32,
    pub short_game: bool,
    pub bases: bool,
    pub super_weapons: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,
    pub multi_engineer: bool,
    pub build_off_ally: bool,
    pub bridges_destroyable: bool,
    pub allies_allowed: bool,
    pub harvester_truce: bool,
    pub fog_of_war: bool,
}

impl RecordedSettings {
    pub(super) fn read(ini: &IniFile) -> Result<Self> {
        let main = ini
            .section("Settings")
            .ok_or(RecordingError::Damaged("settings"))?;
        if let Some(what) = unsupported(ini, main) {
            return Err(RecordingError::UnsupportedMatch(what.to_owned()));
        }
        let mut players = vec![player(main, true)?];
        for other in 1..MAX_PLAYERS {
            if let Some(section) = ini.section(&format!("Other{other}")) {
                players.push(player(section, false)?);
            }
        }
        // The game gives out houses by color (CreateHouses 0x00687F66). Each
        // computer lists its own player first, so equal colors would leave
        // the order open.
        players.sort_by_key(|player| player.color);
        if players
            .iter()
            .zip(players.iter().skip(1))
            .any(|(a, b)| a.color == b.color)
        {
            return Err(RecordingError::Damaged("player list"));
        }
        // The client names a start by the house's position, not by `MyIndex`.
        let starts = ini.section_or_empty("SpawnLocations");
        for (player, tag) in players.iter_mut().zip(HOUSES) {
            player.start = small(starts, tag)?.map(|start| start.min(7));
        }
        let text = |key, default| main.read_string(key, default, 256);
        Ok(Self {
            players,
            game_mode: text("GameMode", "1"),
            map_name: text("UIMapName", ""),
            client_version: text("GamePackageVersion", ""),
            ra2_mode: main.read_bool("Ra2Mode", false),
            tournament: main.read_int("Tournament", 0),
            credits: main.read_int("Credits", 10000),
            unit_count: main.read_int("UnitCount", 0),
            tech_level: main.read_int("TechLevel", 10),
            short_game: main.read_bool("ShortGame", false),
            bases: main.read_bool("Bases", true),
            super_weapons: main.read_bool("Superweapons", true),
            crates: main.read_bool("Crates", false),
            mcv_redeploy: main.read_bool("MCVRedeploy", true),
            multi_engineer: main.read_bool("MultiEngineer", false),
            build_off_ally: main.read_bool("BuildOffAlly", false),
            bridges_destroyable: main.read_bool("BridgeDestroy", true),
            allies_allowed: main.read_bool("AlliesAllowed", false),
            harvester_truce: main.read_bool("HarvesterTruce", false),
            fog_of_war: main.read_bool("FogOfWar", false),
        })
    }
}

/// The names of the houses in the sections that list one value for each.
const HOUSES: [&str; MAX_PLAYERS] = [
    "Multi1", "Multi2", "Multi3", "Multi4", "Multi5", "Multi6", "Multi7", "Multi8",
];
const ALLIES: [&str; MAX_PLAYERS] = [
    "HouseAllyOne",
    "HouseAllyTwo",
    "HouseAllyThree",
    "HouseAllyFour",
    "HouseAllyFive",
    "HouseAllySix",
    "HouseAllySeven",
    "HouseAllyEight",
];

/// The first setting that changes the match in a way nothing here can pass
/// on. Leaving it out would make the match look like an ordinary one.
fn unsupported(ini: &IniFile, main: &IniSection) -> Option<&'static str> {
    let spectators = ini.section_or_empty("IsSpectator");
    let credits = ini.section_or_empty("CreditsFactor");
    let handicaps = ini.section_or_empty("HandicapDifficulty");
    let person_watches = |other: usize| {
        ini.section(&format!("Other{other}"))
            .is_some_and(|section| section.read_bool("IsSpectator", false))
    };
    let allied = |house: &str| {
        let allies = ini.section_or_empty(&format!("{house}_Alliances"));
        ALLIES.iter().any(|key| allies.read_int(key, -1) != -1)
    };
    let checks: [(bool, &'static str); 10] = [
        (
            main.read_int("AIPlayers", 0) != 0,
            "a match with AI players",
        ),
        (
            main.read_bool("IsSpectator", false)
                || (1..MAX_PLAYERS).any(person_watches)
                || HOUSES
                    .iter()
                    .any(|house| spectators.read_bool(house, false)),
            "a match with spectators",
        ),
        (
            HOUSES.iter().any(|house| allied(house)),
            "a match with alliances set in the lobby",
        ),
        (
            HOUSES
                .iter()
                .any(|house| credits.read_double(house, 1.0) != 1.0),
            "a match with different starting credits (CreditsFactor)",
        ),
        (
            HOUSES
                .iter()
                .any(|house| handicaps.read_int(house, -1) != -1),
            "a match with handicaps (HandicapDifficulty)",
        ),
        (
            !main.read_bool("SpecialHouseIsAlly", true),
            "a match with SpecialHouseIsAlly off",
        ),
        (
            main.read_bool("ContinueWithoutHumans", false),
            "a match with ContinueWithoutHumans on",
        ),
        (
            main.read_bool("DefeatedBecomesObserver", false),
            "a match with DefeatedBecomesObserver on",
        ),
        (
            main.read_bool("LoadSaveGame", false),
            "a match continued from a saved game",
        ),
        (
            main.read_bool("IsSinglePlayer", false),
            "a campaign mission",
        ),
    ];
    checks
        .into_iter()
        .find_map(|(uses, what)| uses.then_some(what))
}

fn player(section: &IniSection, recorder: bool) -> Result<RecordedPlayer> {
    Ok(RecordedPlayer {
        name: section.read_string("Name", "", 512),
        country: small(section, "Side")?,
        color: small(section, "Color")?.ok_or(RecordingError::Damaged("player list"))?,
        start: None,
        recorder,
    })
}

fn small(section: &IniSection, key: &str) -> Result<Option<u8>> {
    match section.read_int(key, -1) {
        ..=-1 => Ok(None),
        value => u8::try_from(value)
            .map(Some)
            .map_err(|_| RecordingError::Damaged("player list")),
    }
}
