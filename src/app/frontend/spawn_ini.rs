//! Parser and adapter for the `-SPAWN` (`spawn.ini`) launch contract.
//!
//! Input keys, defaults, slot ordering, and campaign difficulty follow the
//! external `spawn.ini` spawner format rather than VERA's lobby defaults.
//!
//! This boundary admits one local human in any row of the MPModesMD.ini the
//! game loaded, network launches in the stock YR modes, and stock YR
//! campaigns. A game read the Ares way also carries allocated custom Country
//! identities into Battle startup. External campaigns supply a Scenario; a
//! launcher catalog selects its matching mission, and retail retains record 0. Multiplayer files (`PlayerCount>1` or `[Relay]`, docs/en/spawn.md)
//! normalize into a canonical source-ordered session plus a relay or direct
//! transport.
//! It does not load native saves or load extension DLLs.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::app::lan_service::lobby::direct_target;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::skirmish_colors::{FIRST_EXTRA_PRIORITY, MAX_EXTRA_COLORS, OBSERVER_PRIORITY};
use crate::sim::game_options::is_selectable_game_speed;
use crate::skirmish_launch::{
    AiDifficulty, BotSeat, LaunchCountry, LaunchHumanRole, LaunchStartPosition, LaunchTeam,
    NETWORK_PLAYER_SLOT_COUNT, SKIRMISH_MAX_SLOT_COUNT, SKIRMISH_PLAYER_SLOT_COUNT, SkirmishAiSlot,
    SkirmishHumanSlot, SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLaunchSession,
    SkirmishLocalSlot,
};
use crate::skirmish_modes::{ModeStartEffect, SkirmishGameMode, mode_by_id};

#[derive(Debug)]
pub struct SpawnRequest {
    pub game: SpawnGame,
    pub game_speed: i32,
    /// Optional per-launch choice, admitted only for offline games.
    pub offline_cheats: Option<bool>,
    pub seed: Option<u32>,
    /// *(VERA)* Optional `[Settings] Expected*` values a launcher read from
    /// `vera20k --probe`; the launch is rejected at start when they differ.
    pub expected: SpawnExpectations,
    /// *(VERA)* Optional `[Settings] Ares=Auto|On|Off`: the Ares setting this
    /// launch plays instead of VERA.INI's (`util::ares_launch::AresSetting`).
    /// An unknown value reads as Auto.
    pub ares_setting: Option<crate::util::ares_launch::AresSetting>,
    /// *(VERA)* Optional `[Settings] Phobos=Auto|On|Off`: the Phobos setting
    /// this launch plays instead of VERA.INI's
    /// (`util::phobos_launch::PhobosSetting`). An unknown value reads as Auto.
    pub phobos_setting: Option<crate::util::phobos_launch::PhobosSetting>,
    /// The launch file, read again once the mode roster is loaded
    /// ([`SpawnRequest::admit_loaded_modes`]).
    text: String,
    /// Snapshot the external palette for the second parse after mode selection.
    client_colors: Option<u8>,
    /// `[Relay] Room`'s file name until [`SpawnRequest::read`] reads it
    /// beside the launch file.
    room_file: Option<String>,
}

/// One MPModesMD.ini row by id, or none.
type ModeRow<'a> = &'a dyn Fn(i32) -> Option<SkirmishLaunchMode>;

/// `[Settings] GameMode` (Spawner.Config.cpp reads it into `MPModeIndex`). The
/// launcher owns which maps a mode may use: the file names one fixed map, so
/// `IsValidMap` (`0x005D63E0`) has no list to filter.
fn spawn_mode(settings: &IniSection, row: ModeRow<'_>) -> Result<SkirmishLaunchMode> {
    let id = integer(settings, "GameMode", crate::skirmish_launch::BATTLE_MODE_ID)?;
    row(id).with_context(|| format!("GameMode={id} has no MPModesMD.ini row"))
}

/// The team choices network setup offers a mode (`view.rs`' Team column and
/// `team_choices`): none without AlliesAllowed, no "None" with MustAlly.
fn validate_mode_teams(mode: &SkirmishLaunchMode, teams: &[LaunchTeam]) -> Result<()> {
    if !mode.allies_allowed {
        ensure!(
            teams.iter().all(|team| *team == LaunchTeam::None),
            "GameMode={} does not allow teams",
            mode.id
        );
    }
    if mode.must_ally {
        ensure!(
            !teams.contains(&LaunchTeam::None),
            "GameMode={} requires every house on a team",
            mode.id
        );
    }
    Ok(())
}

/// `[Settings] ExpectedVersion`, `ExpectedRulesDigest`, `ExpectedMapDigest`
/// (docs/en/spawn.md). Absent values are not checked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SpawnExpectations {
    pub version: Option<String>,
    /// Lowercase SHA-256 hex of the multiplayer rules agreement.
    pub rules_digest: Option<String>,
    /// Lowercase SHA-256 hex of the client map's physical bytes.
    pub map_digest: Option<String>,
}

impl SpawnExpectations {
    fn parse(settings: &IniSection) -> Result<Self> {
        let digest = |key: &str| -> Result<Option<String>> {
            if !settings.is_present(key) {
                return Ok(None);
            }
            let value = text(settings, key)?.to_ascii_lowercase();
            ensure!(
                value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "[Settings] {key} must be 64 hexadecimal digits"
            );
            Ok(Some(value))
        };
        Ok(Self {
            version: settings
                .is_present("ExpectedVersion")
                .then(|| text(settings, "ExpectedVersion"))
                .transpose()?,
            rules_digest: digest("ExpectedRulesDigest")?,
            map_digest: digest("ExpectedMapDigest")?,
        })
    }

    /// The first expectation this build, its rules or the map contradicts.
    pub fn mismatch(
        &self,
        version: &str,
        rules_digest: impl FnOnce() -> Result<String>,
        map_digest: impl FnOnce() -> Result<String>,
    ) -> Result<()> {
        if let Some(expected) = &self.version {
            ensure!(
                expected == version,
                "ExpectedVersion {expected:?} does not match this build's version {version:?}"
            );
        }
        self.rules_mismatch(rules_digest)?;
        if let Some(expected) = &self.map_digest {
            let actual = map_digest()?;
            ensure!(
                *expected == actual,
                "ExpectedMapDigest {expected} does not match the client map's SHA-256 {actual}"
            );
        }
        Ok(())
    }

    /// `ExpectedRulesDigest` against the digest of the rules this launch
    /// plays: a [`RulesMismatch`] when they differ.
    pub fn rules_mismatch(
        &self,
        rules_digest: impl FnOnce() -> Result<String>,
    ) -> Result<()> {
        if let Some(expected) = &self.rules_digest {
            let actual = rules_digest()?;
            if *expected != actual {
                return Err(RulesMismatch {
                    message: format!(
                        "ExpectedRulesDigest {expected} does not match the local rules digest {actual}"
                    ),
                    parts: None,
                }
                .into());
            }
        }
        Ok(())
    }
}

/// The launch's rules differ from the `ExpectedRulesDigest` the launcher
/// probed: the launch report names the failure and this game's parts
/// (docs/en/spawn.md, "Rules parts").
#[derive(Debug)]
pub struct RulesMismatch {
    message: String,
    /// This game's rules parts for the launched mode, once read.
    pub parts: Option<crate::app::rules_parts::RulesParts>,
}

impl std::fmt::Display for RulesMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RulesMismatch {}

#[derive(Debug)]
pub enum SpawnGame {
    Skirmish(Box<SkirmishLaunchSession>),
    Campaign(CampaignSpawn),
    Network(Box<NetworkSpawn>),
}

/// A multiplayer Battle launch. `session.humans` is in canonical SourceIndex
/// order and every row index is shared, so each participant derives the same
/// session apart from `local_player_index`.
#[derive(Debug)]
pub struct NetworkSpawn {
    pub session: SkirmishLaunchSession,
    pub transport: SpawnTransport,
}

impl NetworkSpawn {
    /// The launch plays an online room's rules (`[Relay] Room`).
    pub fn plays_room(&self) -> bool {
        matches!(&self.transport, SpawnTransport::Relay(relay) if relay.room.is_some())
    }
}

#[derive(Debug)]
pub enum SpawnTransport {
    Relay(RelaySpawn),
    /// Desktop direct UDP between the listed endpoints (VERA LAN protocol).
    Direct(DirectSpawn),
    /// *(VERA)* A launch file read only for what its match would play
    /// ([`SpawnRequest::read_preview`], `--probe --start`): its transport
    /// is not read, and it is never played.
    Preview,
}

/// How a launch file's transport (`[Relay]`, else the `[OtherN]` peers) is
/// read: for a launch, or not at all for a preview.
type TransportReader = fn(&IniFile, &IniSection, &SkirmishLaunchSession) -> Result<SpawnTransport>;

/// [`TransportReader`] of a preview: a launcher's start probe reads a
/// launch file its lobby rendered without a relay grant.
fn preview_transport(
    _: &IniFile,
    _: &IniSection,
    _: &SkirmishLaunchSession,
) -> Result<SpawnTransport> {
    Ok(SpawnTransport::Preview)
}

/// The `game_started` identity and grant a launcher service handed over.
pub struct RelaySpawn {
    pub address: SocketAddr,
    pub match_id: String,
    pub player_id: String,
    pub grant: crate::app::shell_wol::DecodedRelayGrant,
    /// HTTPS origin (loopback HTTP allowed) of the match API.
    pub service_url: String,
    /// `[Relay] GatewayUrl`: the browser build's WebSocket gateway to `address`
    /// (WSS origin, loopback WS allowed); without it, the compiled one. Desktop
    /// sends UDP to `address` and does not use it.
    pub gateway_url: Option<String>,
    /// Bearer for `service_url`. A watcher's only polls for its renewals.
    pub token: String,
    /// `[Relay] Ticket` is a watch ticket (docs/en/spawn.md "Watching"): this
    /// game watches the match from its first frame, controls nothing and
    /// sends the match service nothing but its renewal polls.
    pub watch: bool,
    /// The launch speed the ordering certificate's fixed clock names.
    pub game_speed: i32,
    /// `[Relay] AdmissionTimeout`: the client's relay connection deadline.
    pub admission_timeout: crate::util::time::Duration,
    /// `[Relay] ResumePings`/`ResumeCursor`: this process replaces one that
    /// left a match already under way.
    pub resume: Option<RelayResume>,
    /// `[Relay] Cursor`: where the launcher's reading of its session's
    /// events ended; this game reads the events after it. 0 without it.
    pub cursor: u64,
    /// `[Relay] BackToRoom`: whether `finish` asks the lobby to return this
    /// player to their game room for a rematch (`back_to_room: true`).
    pub back_to_room: bool,
    /// `[Relay] LeaveKeepsPlace`: whether the launcher offers a player who
    /// quits the way back to the match (docs/en/spawn.md "Coming back").
    pub leave_keeps_place: bool,
    /// `[Relay] Room` (docs/en/spawn.md "Online rooms"): the room this
    /// match plays, whose mode settings, options and seats
    /// [`SpawnRequest::read`] put in the session.
    pub room: Option<crate::app::spawn_room::SpawnRoom>,
}

/// What a returning player's new process cannot measure or read again: the
/// agreed timing every client started with, and where its event history ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayResume {
    pub pings: Vec<i32>,
    pub cursor: u64,
}

// The grant and bearer are credentials; never let a launch log print them.
impl std::fmt::Debug for RelaySpawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelaySpawn")
            .field("address", &self.address)
            .field("match_id", &self.match_id)
            .field("player_id", &self.player_id)
            .field("service_url", &self.service_url)
            .field("gateway_url", &self.gateway_url)
            .field("game_speed", &self.game_speed)
            .field("admission_timeout", &self.admission_timeout)
            .field("resume", &self.resume)
            .field("cursor", &self.cursor)
            .field("back_to_room", &self.back_to_room)
            .field("leave_keeps_place", &self.leave_keeps_place)
            .field(
                "room",
                &self
                    .room
                    .as_ref()
                    .map(|room| &room.official_ruleset.version),
            )
            .field("watch", &self.watch)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct DirectSpawn {
    pub local_port: u16,
    /// Indexed by SourceIndex; `None` at the local source.
    pub peers: Vec<Option<SocketAddr>>,
}

#[derive(Debug)]
pub struct CampaignSpawn {
    pub scenario: String,
    pub scenario_directory: Option<PathBuf>,
    /// Client catalog metadata; this is not an index into retail BATTLEMD.INI.
    pub campaign_id: i32,
    pub side: u8,
    /// Campaign human convention: 0 Easy, 1 Normal, 2 Hard.
    pub difficulty: i32,
    pub build_off_ally: bool,
}

impl CampaignSpawn {
    /// Normalize an external campaign selection through the ordinary campaign
    /// startup owner. CampaignID and Side remain client metadata, never indexes
    /// into Country/HouseType or the Campaign array.
    pub fn prepare_startup(
        self,
        catalog: &crate::rules::campaigns::CampaignRegistry,
        game_speed: i32,
        clock: &mut impl crate::app::match_bootstrap::MatchSeedClock,
    ) -> Result<crate::app::match_bootstrap::PreparedCampaignStartup> {
        anyhow::ensure!(
            self.scenario.is_empty() || crate::map::source::is_logical_name(&self.scenario),
            "campaign Scenario {:?} is not a map name",
            self.scenario
        );
        // A launcher selector identifies an authored mission by its Scenario.
        // Preserve its row and physical spelling through the same start as the menu.
        let listed = if catalog.is_client_catalog() {
            let requested = self.scenario.replace('\\', "/");
            let found = catalog
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.scenario().eq_ignore_ascii_case(&requested));
            anyhow::ensure!(
                found.is_some() || !requested.contains('/') || self.scenario_directory.is_some(),
                "Campaign Scenario {:?} has no launch directory",
                self.scenario
            );
            found
        } else {
            None
        };
        let (campaign_index, scenario, directory) = if let Some((index, entry)) = listed {
            anyhow::ensure!(
                entry.enabled(),
                "Launcher mission {} is disabled",
                entry.id()
            );
            (index, None, None)
        } else {
            // External spawners start the explicit scenario name directly
            // while keeping campaign record 0 independent of filename, Side
            // and CampaignID. This includes a launcher's generated
            // spawnmap.ini beside spawn.ini.
            (0, Some(self.scenario.as_str()), self.scenario_directory)
        };
        crate::app::match_bootstrap::prepare_campaign_startup_at_index(
            catalog,
            campaign_index,
            self.difficulty,
            scenario,
            Some(crate::app::match_bootstrap::CampaignLaunchOptions {
                game_speed,
                build_off_ally: self.build_off_ally,
                scenario_directory: directory,
            }),
            clock,
        )
        .with_context(|| {
            format!(
                "campaign record {campaign_index} unavailable for Scenario {:?}",
                self.scenario
            )
        })
    }
}

impl SpawnRequest {
    pub fn read(path: &Path) -> Result<Self> {
        Self::read_with(path, false)
    }

    /// *(VERA)* [`Self::read`] for a start probe (docs/en/spawn.md "Start
    /// probe"): the same launch, map and modes, without its transport, so a
    /// launcher can learn what the match would play before its lobby grants
    /// a relay. A multiplayer launch reads as a network one whatever its
    /// transport; it cannot play a `[Relay] Room`.
    pub fn read_preview(path: &Path) -> Result<Self> {
        Self::read_with(path, true)
    }

    fn read_with(path: &Path, preview: bool) -> Result<Self> {
        // The client writes UTF-8 and the Spawner explicitly decodes player
        // names as UTF-8. Retail IniFile::from_bytes instead widens bytes.
        let text = crate::util::file_system::read_to_string(path)
            .with_context(|| format!("cannot read spawn launch file {}", path.display()))?;
        // The browser's in-memory paths are rooted already, and
        // `std::path::absolute` is unsupported on wasm32-unknown-unknown
        // (where `is_absolute` also requires a Windows-style prefix).
        let absolute = if path.is_absolute() || cfg!(target_os = "unknown") && path.has_root() {
            path.to_owned()
        } else {
            std::path::absolute(path)?
        };
        let directory = absolute.parent().context("launch file has no directory")?;
        // A preview rejects room launches without opening their room file.
        let (ra2_room, read_transport): (bool, TransportReader) = if preview {
            (false, preview_transport)
        } else {
            (peek_ra2_room(&text, directory), transport)
        };
        let mut request = Self::parse_for_edition(&text, ra2_room, read_transport, || {
            crate::assets::client_install::contiguous_player_colors(directory)
        })
        .with_context(|| format!("invalid spawn launch file {}", path.display()))?;
        if let Some(file) = request.room_file.take() {
            let SpawnGame::Network(network) = &mut request.game else {
                unreachable!("[Relay] makes a network launch");
            };
            let room = crate::app::spawn_room::SpawnRoom::read(&directory.join(file))?;
            room.apply(&mut network.session)?;
            let SpawnTransport::Relay(relay) = &mut network.transport else {
                unreachable!("[Relay] Room is read with the relay");
            };
            relay.room = Some(room);
        }
        match &mut request.game {
            SpawnGame::Skirmish(session) => {
                // Some launchers write Windows separators even on Unix. Prefer
                // an existing literal filename before trying the portable path.
                if let Some(raw) = session.selected_map_file.as_mut()
                    && raw.contains('\\')
                    && !crate::util::file_system::is_file(directory.join(&*raw))
                {
                    *raw = raw.replace('\\', "/");
                }
                resolve_client_map(directory, session, None)?;
            }
            SpawnGame::Network(network) => {
                let room_map = match &network.transport {
                    SpawnTransport::Relay(relay) => {
                        relay.room.as_ref().and_then(|room| room.map_name())
                    }
                    SpawnTransport::Direct(_) | SpawnTransport::Preview => None,
                };
                resolve_client_map(directory, &mut network.session, room_map)?;
            }
            SpawnGame::Campaign(campaign) => {
                // Keep the logical mission identity for MISSIONMD/MAPSELMD.
                // Campaign startup resolves loose files from this directory;
                // ordinary retail mission names still fall back to MIX assets.
                campaign.scenario_directory = Some(directory.to_owned());
            }
        }
        Ok(request)
    }

    /// Whether `[Relay] Room` pins classic Red Alert 2 (`Some(true)`) or
    /// Yuri's Revenge (`Some(false)`); `None` outside room launches.
    pub fn room_ra2_mode(&self) -> Option<bool> {
        let SpawnGame::Network(network) = &self.game else {
            return None;
        };
        let SpawnTransport::Relay(relay) = &network.transport else {
            return None;
        };
        relay
            .room
            .as_ref()
            .map(|room| room.official_ruleset.is_ra2())
    }

    /// `[Relay] Room` is read beside the launch file ([`Self::read`]): a
    /// launch read from its text alone cannot play the room.
    pub fn check_room_read(&self) -> Result<()> {
        ensure!(
            self.room_file.is_none(),
            "[Relay] Room needs the launch file's folder"
        );
        Ok(())
    }

    /// Checks an offline launch against the stock Battle row whatever its
    /// GameMode: the rows are known once the game loaded them, when
    /// [`Self::admit_loaded_modes`] reads the launch again.
    pub fn parse(text: &str) -> Result<Self> {
        Self::parse_for_edition(text, false, transport, || None)
    }

    fn parse_for_edition(
        text: &str,
        ra2_room: bool,
        read_transport: TransportReader,
        read_colors: impl FnOnce() -> Option<u8>,
    ) -> Result<Self> {
        Self::parse_with_modes(
            text,
            &|_| SkirmishLaunchMode::stock(crate::skirmish_launch::BATTLE_MODE_ID),
            if ra2_room {
                &SkirmishLaunchMode::stock_ra2
            } else {
                &SkirmishLaunchMode::stock
            },
            read_transport,
            read_colors,
        )
    }

    /// Spawner.cpp sets `MPGameModeClass::Get(MPModeIndex)`, else `Get(1)`,
    /// after `0x005D7CE0` loaded MPModesMD.ini, so a mod's own rows start too.
    /// An offline launch is read again against that roster, or the stock rows
    /// when none loaded; the map stays the one [`Self::read`] resolved.
    pub fn admit_loaded_modes(self, modes: &[SkirmishGameMode]) -> Result<Self> {
        let SpawnGame::Skirmish(admitted) = &self.game else {
            return Ok(self);
        };
        let mut request = Self::parse_with_modes(
            &self.text,
            &|id| {
                if modes.is_empty() {
                    SkirmishLaunchMode::stock(id)
                } else {
                    mode_by_id(modes, id).map(SkirmishLaunchMode::from_game_mode)
                }
            },
            &SkirmishLaunchMode::stock,
            transport,
            || self.client_colors,
        )?;
        if let SpawnGame::Skirmish(session) = &mut request.game {
            session.selected_map_file = admitted.selected_map_file.clone();
        }
        Ok(request)
    }

    /// Refuse a Country or campaign Side the opened game does not read. The
    /// launch file is read before its game opens, so [`Self::parse`] admits
    /// the Ares widths; `ares` is whether the game is read the Ares way
    /// (`ProcessAssets::reads_ares_way`).
    pub fn check_country_limits(&self, ares: bool) -> Result<()> {
        let session = match &self.game {
            SpawnGame::Skirmish(session) => &**session,
            SpawnGame::Network(network) => &network.session,
            SpawnGame::Campaign(campaign) => {
                let max = max_campaign_side(ares);
                ensure!(
                    i32::from(campaign.side) <= max,
                    "[Settings] Side={} must be in 0..={max}: only an Ares game reads more; \
                     select a mod that ships ares.mix, or set Ares to On",
                    campaign.side
                );
                return Ok(());
            }
        };
        let max = max_spawn_country_index(ares);
        // VERA shared control: a shared House plays its leader's Country.
        let countries = session
            .humans_with_house_leaders()
            .filter(|(index, human, leader)| index == leader && !human.is_observer())
            .map(|(_, human, _)| human.slot.country)
            .chain(session.opponents.iter().map(|opponent| opponent.country));
        for country in countries {
            ensure!(
                i32::from(country.raw_index()) <= max,
                "Country {} must be in 0..={max}: only an Ares game reads more; \
                 select a mod that ships ares.mix, or set Ares to On",
                country.raw_index()
            );
        }
        Ok(())
    }

    fn parse_with_modes(
        text: &str,
        offline_row: ModeRow<'_>,
        network_row: ModeRow<'_>,
        read_transport: TransportReader,
        read_colors: impl FnOnce() -> Option<u8>,
    ) -> Result<Self> {
        let ini = IniFile::from_str(text.trim_start_matches('\u{feff}'));
        let settings = ini
            .section("Settings")
            .context("missing [Settings] section")?;
        ensure!(
            !boolean(settings, "Ra2Mode", false)?,
            "Ra2Mode is unsupported; select a Yuri's Revenge mission"
        );
        ensure!(
            !boolean(settings, "ForceMultiplayer", false)?,
            "multiplayer launches are unsupported"
        );
        let player_count = ranged(
            settings,
            "PlayerCount",
            1,
            1,
            NETWORK_PLAYER_SLOT_COUNT as i32,
        )? as usize;
        // A launcher may host one human against AI while the relay and match
        // service still own the clock and lifecycle.
        let multiplayer = player_count > 1 || ini.section("Relay").is_some();
        ensure!(
            !boolean(settings, "IsSpectator", false)?,
            "spectator launches are unsupported"
        );
        ensure!(
            !boolean(settings, "LoadSaveGame", false)?,
            "external/native saved games are unsupported"
        );
        ensure!(
            !boolean(settings, "ReadMissionSection", false)?,
            "custom [GameMissionConfig] metadata is unsupported"
        );
        for index in player_count..NETWORK_PLAYER_SLOT_COUNT {
            ensure!(
                ini.section(&format!("Other{index}")).is_none(),
                "[Other{index}] requests an additional human player"
            );
        }

        let mut game_speed = integer(settings, "GameSpeed", 0)?;
        ensure!(
            u8::try_from(game_speed).is_ok_and(is_selectable_game_speed),
            "GameSpeed={game_speed} is not a selectable game speed"
        );
        let seed = settings
            .is_present("Seed")
            .then(|| integer(settings, "Seed", 0))
            .transpose()?
            .map(|seed| seed as u32);
        // Every participant must draw the same match RNG stream.
        ensure!(
            !multiplayer || seed.is_some(),
            "multiplayer launches require [Settings] Seed"
        );
        let expected = SpawnExpectations::parse(settings)?;
        let scenario = settings.read_string("Scenario", "spawnmap.ini", 260);
        ensure!(
            !scenario.is_empty(),
            "[Settings] Scenario must not be empty"
        );
        let mut client_colors = None;
        let game = if boolean(settings, "IsSinglePlayer", false)? {
            ensure!(!multiplayer, "multiplayer campaigns are unsupported");
            ensure!(
                expected.rules_digest.is_none() && expected.map_digest.is_none(),
                "ExpectedRulesDigest and ExpectedMapDigest apply to Battle launches only"
            );
            let difficulty = ranged(settings, "DifficultyModeHuman", 1, 0, 2)?;
            let computer = ranged(settings, "DifficultyModeComputer", 1, 0, 2)?;
            ensure!(
                computer == 2 - difficulty,
                "independent campaign human/computer difficulties are unsupported (expected computer {})",
                2 - difficulty
            );
            SpawnGame::Campaign(CampaignSpawn {
                scenario,
                scenario_directory: None,
                campaign_id: integer(settings, "CampaignID", -1)?,
                // The widest Side any game reads: the opened game's own limit
                // applies at start (`SpawnRequest::check_country_limits`).
                side: ranged(settings, "Side", 0, 0, max_campaign_side(true))? as u8,
                difficulty,
                build_off_ally: boolean(settings, "BuildOffAlly", false)?,
            })
        } else if multiplayer {
            // *(VERA)* Network launches keep the stock rows `--probe` lists
            // (classic RA2 rows when `[Relay] Room` pins an RA2 release).
            let mut session = skirmish(
                &ini,
                settings,
                scenario,
                game_speed,
                player_count,
                network_row,
                None,
            )?;
            let transport = read_transport(&ini, settings, &session)?;
            if let SpawnTransport::Relay(relay) = &transport {
                // The relay runs the certificate's fixed clock; a different
                // local speed would desynchronize every participant.
                ensure!(
                    !settings.is_present("GameSpeed") || game_speed == relay.game_speed,
                    "[Settings] GameSpeed={game_speed} disagrees with the relay clock (GameSpeed={})",
                    relay.game_speed
                );
                game_speed = relay.game_speed;
                session.options.game_speed = game_speed;
            }
            SpawnGame::Network(Box::new(NetworkSpawn { transport, session }))
        } else {
            // CnCNet exports the untranslated mode and map labels alongside
            // zero-based GameColorIndex values. VERA launchers use priorities
            // even when the launch file lives in the same directory.
            if settings.is_present("UIGameMode") && settings.is_present("UIMapName") {
                client_colors = read_colors()
                    .filter(|&n| n > OBSERVER_PRIORITY && i32::from(n) <= max_spawn_color_index());
            }
            SpawnGame::Skirmish(Box::new(skirmish(
                &ini,
                settings,
                scenario,
                game_speed,
                player_count,
                &|id| {
                    offline_row(id).or_else(|| offline_row(crate::skirmish_launch::BATTLE_MODE_ID))
                },
                client_colors,
            )?))
        };
        let ares_setting = settings.is_present("Ares").then(|| {
            let text = settings.read_string("Ares", "", 32);
            crate::util::ares_launch::AresSetting::parse(&text).unwrap_or_else(|| {
                log::warn!(
                    "[Settings] Ares={text:?} is not Auto, On or Off; this launch plays Auto"
                );
                Default::default()
            })
        });
        let phobos_setting = settings.is_present("Phobos").then(|| {
            let text = settings.read_string("Phobos", "", 32);
            crate::util::phobos_launch::PhobosSetting::parse(&text).unwrap_or_else(|| {
                log::warn!(
                    "[Settings] Phobos={text:?} is not Auto, On or Off; this launch plays Auto"
                );
                Default::default()
            })
        });
        // A file name beside the launch file, which `read` opens.
        let room_file = match &game {
            SpawnGame::Network(network)
                if matches!(network.transport, SpawnTransport::Relay(_)) =>
            {
                let relay = ini.section("Relay").expect("relay launch");
                relay
                    .is_present("Room")
                    .then(|| {
                        let file = self::text(relay, "Room")?;
                        ensure!(
                            crate::map::source::is_logical_name(&file)
                                && !file.contains(['/', '\\']),
                            "[Relay] Room must name a file beside the launch file"
                        );
                        Ok(file)
                    })
                    .transpose()?
            }
            // A room's rules come with its relay grant, which a preview
            // leaves unread (`SpawnRequest::read_preview`).
            SpawnGame::Network(network) if matches!(network.transport, SpawnTransport::Preview) => {
                ensure!(
                    !ini.section("Relay")
                        .is_some_and(|relay| relay.is_present("Room")),
                    "a start probe cannot play [Relay] Room"
                );
                None
            }
            _ => None,
        };
        Ok(Self {
            game,
            game_speed,
            offline_cheats: (!multiplayer && settings.is_present("OfflineCheats"))
                .then(|| boolean(settings, "OfflineCheats", false))
                .transpose()?,
            seed,
            expected,
            ares_setting,
            phobos_setting,
            text: text.to_owned(),
            client_colors,
            room_file,
        })
    }
}

fn peek_ra2_room(text: &str, directory: &Path) -> bool {
    let ini = IniFile::from_str(text.trim_start_matches('\u{feff}'));
    let Some(relay) = ini.section("Relay") else {
        return false;
    };
    if !relay.is_present("Room") {
        return false;
    }
    let Ok(file) = self::text(relay, "Room") else {
        return false;
    };
    if !crate::map::source::is_logical_name(&file) || file.contains(['/', '\\']) {
        return false;
    }
    crate::app::spawn_room::SpawnRoom::read(&directory.join(file))
        .is_ok_and(|room| room.official_ruleset.is_ra2())
}

fn resolve_client_map(
    directory: &Path,
    session: &mut SkirmishLaunchSession,
    room_map: Option<&str>,
) -> Result<()> {
    // The client writes the final map beside spawn.ini, not in the
    // separate retail asset root. Require that exact file: falling
    // back to an old retail spawnmap.ini could start the wrong game.
    let raw = session
        .selected_map_file
        .as_deref()
        .expect("parsed scenario");
    let scenario = directory.join(raw);
    if crate::util::file_system::is_file(&scenario) {
        session.selected_map_file = Some(
            scenario
                .to_str()
                .context("client map path is not UTF-8")?
                .to_owned(),
        );
        return Ok(());
    }
    // An official retail MIX map in a `[Relay] Room` launch is named directly
    // by its logical filename (`Scenario=HECK.MAP`) instead of staging a copy
    // beside `spawn.ini`; `load_network_map_ini` resolves it from the retail
    // folder and MIX archives and `ExpectedMapDigest` checks its SHA-256.
    if room_map.is_some_and(|expected| expected.eq_ignore_ascii_case(raw))
        && !raw.eq_ignore_ascii_case("spawnmap.ini")
        && crate::map::source::is_logical_name(raw)
        && !raw.contains(['/', '\\'])
    {
        session.selected_map_file = Some(raw.to_owned());
        return Ok(());
    }
    bail!("client map not found: {}", scenario.display());
}

/// House slot `MultiN` is index N-1: the local human is house 0, `[OtherK]`
/// house K, and AI houses follow every human. Session rows are shared by all
/// participants instead: a human's row is its SourceIndex and an AI's row is
/// its house slot, so both forms coincide for a single player.
fn skirmish(
    ini: &IniFile,
    settings: &IniSection,
    scenario: String,
    game_speed: i32,
    player_count: usize,
    mode_row: ModeRow<'_>,
    client_colors: Option<u8>,
) -> Result<SkirmishLaunchSession> {
    let mode = spawn_mode(settings, mode_row)?;
    // The external client's default (Yes) is the ordinary offline
    // Post_Map_Init pass at 0x00686A9E. Retain the network profile check.
    let multiplayer = player_count > 1 || ini.section("Relay").is_some();
    ensure!(
        !boolean(settings, "SpecialHouseIsAlly", true)? || !multiplayer,
        "SpecialHouseIsAlly=Yes is unsupported; use the VERA client profile"
    );
    // *(VERA)* One human is admitted as a network room admits it, in any mode,
    // because a lobby plays every one-human game without a relay. Retail
    // Skirmish lists only Battle and Free for All (`0x005D6263`), which VERA's
    // Skirmish screen keeps. Without a relay that game seats as many houses
    // as offline Skirmish (`SKIRMISH_MAX_SLOT_COUNT`); a network launch keeps
    // the relay's thirty sources.
    let house_limit = if multiplayer {
        NETWORK_PLAYER_SLOT_COUNT
    } else {
        SKIRMISH_MAX_SLOT_COUNT
    };
    let ai_count = ranged(
        settings,
        "AIPlayers",
        0,
        0,
        (house_limit - player_count) as i32,
    )? as usize;
    let handicaps = ini.section_or_empty("HouseHandicaps");
    let mut active = Vec::new();
    let mut rows = Vec::new();
    // VERA shared control: in a mode with shared starts, humans who write one
    // start share its House (`humans_with_house_leaders`).
    let shared_starts = mode.class.policy().shared_start_positions;
    let mut held_starts = [None; SKIRMISH_MAX_SLOT_COUNT];
    let mut humans: Vec<Option<SkirmishHumanSlot>> = vec![None; player_count];
    let mut names = std::collections::BTreeSet::new();
    let mut local_player_index = 0;

    for house in 0..player_count {
        let section = if house == 0 {
            settings
        } else {
            ini.section(&format!("Other{house}"))
                .with_context(|| format!("PlayerCount={player_count} requires [Other{house}]"))?
        };
        let source = if multiplayer {
            source_index(section, player_count)?
        } else {
            0
        };
        ensure!(humans[source].is_none(), "duplicate SourceIndex {source}");
        let name = if multiplayer {
            let name = section.read_string("Name", "", 512);
            ensure!(!name.is_empty(), "[{}] Name is required", section.name);
            // Network sessions bind peers by name; native names are
            // case-insensitive.
            ensure!(
                names.insert(name.to_lowercase()),
                "duplicate player name {name:?}"
            );
            name
        } else {
            section.read_string("Name", "Player", 512)
        };
        // docs/en/spawn.md: a human may watch. Spectators take no country,
        // colour or start; scenario startup normalizes them. *(VERA)* One
        // person alone may watch too, as the Skirmish page's Observer does,
        // while two or more AI play (checked below).
        let observer = spectator(ini, house)?;
        let (country, color) = if observer {
            // A network launch's spectator is normalized with the room's
            // assignments; offline nothing else does, so it takes the
            // observer's colour here, as the Skirmish page's Observer does.
            let color = if multiplayer { 0 } else { OBSERVER_PRIORITY };
            (LaunchCountry::from_country_index(0), color)
        } else {
            (
                country(section, "Side")?,
                color(section, "Color", client_colors)?,
            )
        };
        let start = start(
            ini,
            house,
            house_limit,
            StartHolder::Human {
                shares: shared_starts,
            },
            &mut held_starts,
        )?;
        ensure!(
            !observer || start == LaunchStartPosition::Auto,
            "spectator Multi{} cannot have a start location",
            house + 1
        );
        validate_house_extensions(ini, house)?;
        // MultiN of a human is never an additional AI slot.
        let key = format!("Multi{}", house + 1);
        ensure!(
            integer(handicaps, &key, -1)? == -1,
            "[HouseHandicaps] {key} conflicts with a human player"
        );
        if house == 0 {
            local_player_index = source;
        }
        active.push(house);
        rows.push(source as u8);
        humans[source] = Some(SkirmishHumanSlot {
            raw_slot_index: Some(source as u8),
            name,
            slot: SkirmishLocalSlot {
                country,
                country_random: false,
                color_index: color,
                color_random: false,
                start_position: start,
                team: LaunchTeam::None,
            },
            role: LaunchHumanRole::from_observer(observer),
        });
    }
    // Each source in 0..PlayerCount was taken exactly once above.
    let mut humans: Vec<_> = humans
        .into_iter()
        .map(|human| human.expect("SourceIndex permutation"))
        .collect();

    let mut opponents = Vec::new();
    for raw_slot in player_count..house_limit {
        let key = format!("Multi{}", raw_slot + 1);
        let difficulty = integer(handicaps, &key, -1)?;
        ensure!(
            difficulty == -1 || AiDifficulty::from_seat_code(difficulty).is_some(),
            "[HouseHandicaps] {key} must be -1 or 0..3"
        );
        if difficulty < 0 {
            ensure!(
                !ini.section_or_empty("HouseCountries").is_present(&key)
                    && !ini.section_or_empty("HouseColors").is_present(&key),
                "{key} has AI options but no active HouseHandicaps entry"
            );
            continue;
        }
        ensure!(!spectator(ini, raw_slot)?, "{key} is a spectator");
        validate_house_extensions(ini, raw_slot)?;
        let color_index = color(ini.section_or_empty("HouseColors"), &key, client_colors)?;
        active.push(raw_slot);
        rows.push(raw_slot as u8);
        opponents.push(SkirmishAiSlot {
            raw_slot_index: raw_slot as u8,
            country: country(ini.section_or_empty("HouseCountries"), &key)?,
            country_random: false,
            color_index,
            color_random: false,
            start_position: start(
                ini,
                raw_slot,
                house_limit,
                StartHolder::Ai,
                &mut held_starts,
            )?,
            team: LaunchTeam::None,
            difficulty: AiDifficulty::from_seat_code(difficulty)
                .expect("active AI difficulty was validated"),
        });
    }
    ensure!(
        opponents.len() == ai_count,
        "AIPlayers={ai_count} does not match {} active HouseHandicaps entries",
        opponents.len()
    );
    // `active` lists the humans' houses first, then the AI houses in order.
    let teams = teams(ini, &active, &rows, house_limit)?;
    for (row, team) in rows.iter().zip(&teams).take(player_count) {
        let human = &mut humans[usize::from(*row)];
        ensure!(
            !human.is_observer() || *team == LaunchTeam::None,
            "spectator {} cannot belong to a team",
            human.name
        );
        human.slot.team = *team;
    }
    for (opponent, team) in opponents.iter_mut().zip(&teams[player_count..]) {
        opponent.team = *team;
    }
    // Cooperative's AI rows come from its mode+68 (`0x005C30C0`), whose rows the
    // launcher writes here, so it admits them though setup offers none by hand.
    ensure!(
        ai_count == 0
            || mode.class.policy().lists_in_skirmish
            || mode.class.uses_cooperative_setup(),
        "GameMode={} cannot include AI players",
        mode.id
    );
    // Vtable+BC (`0x005C4F00`) and +98 (`0x005C42C0`).
    ensure!(
        mode.class.policy().observers_allowed || humans.iter().all(|human| !human.is_observer()),
        "GameMode={} cannot have spectators",
        mode.id
    );
    if let Some(limit) = mode.class.policy().setup_player_limit {
        ensure!(
            humans.len() <= limit,
            "GameMode={} admits {limit} human players",
            mode.id
        );
    }
    let options = SkirmishLaunchOptions {
        starting_credits: ranged(settings, "Credits", 10000, 0, i32::MAX)?,
        unit_count: ranged(settings, "UnitCount", 0, 0, i32::MAX)?,
        tech_level: ranged(settings, "TechLevel", 10, 0, 10)?,
        game_speed,
        default_ai_difficulty: ranged(settings, "AIDifficulty", 1, 0, 2)?,
        short_game: boolean(settings, "ShortGame", false)?,
        bases: boolean(settings, "Bases", true)?,
        bridges_destroyable: boolean(settings, "BridgeDestroy", true)?,
        super_weapons: boolean(settings, "Superweapons", true)?,
        build_off_ally: boolean(settings, "BuildOffAlly", false)?,
        crates: boolean(settings, "Crates", false)?,
        mcv_redeploy: boolean(settings, "MCVRedeploy", true)?,
        fog_of_war: boolean(settings, "FogOfWar", false)?,
        // Spawner does not write these stock rules-owned switches, and no stock
        // mode INI sets them: shroud/growth stay enabled.
        shroud: true,
        tiberium_grows: true,
        multi_engineer: boolean(settings, "MultiEngineer", false)?,
        harvester_truce: boolean(settings, "HarvesterTruce", false)?,
        // VERA's own room option, which no spawner writes.
        no_harvester_auto_attack: false,
        // VERA's Upgrade Crate Limit, for a client that offers it; absent,
        // gamemd's own.
        upgrade_crate_limit: crate::sim::game_options::admitted_upgrade_crate_limit(
            ranged(
                settings,
                "UpgradeCrateLimit",
                0,
                0,
                i32::from(crate::sim::game_options::UPGRADE_CRATE_LIMIT_MAX),
            )?
            .into(),
        ),
        extra_upgrade_crates: boolean(settings, "ExtraUpgradeCrates", false)?,
        computer_takeover: boolean(settings, "ComputerTakeover", false)?,
        ally_change_allowed: boolean(settings, "AlliesAllowed", false)?,
        bans: Default::default(),
        teams: None,
        auto_balance: false,
        queue: Vec::new(),
        host_rules: Default::default(),
        seat_credits: Vec::new(),
    };
    let mut session = SkirmishLaunchSession::from_rows(
        mode,
        Some(scenario),
        humans,
        local_player_index,
        opponents,
        options,
    );
    // VERA shared control: a shared House is one participant, and plays its
    // leader's Side, Color and team; its other players' are ignored.
    let houses: Vec<_> = session
        .humans_with_house_leaders()
        .filter(|(index, human, leader)| index == leader && !human.is_observer())
        .map(|(_, human, _)| &human.slot)
        .collect();
    // The lobby's start admission (docs/en/lobby-protocol.md): at least two
    // participants play; spectators may watch AI play too. Each spectator
    // takes an observer House (`ScenarioSession::observer_houses`).
    // Cooperative's partners count even on one House, as at a VERA room's
    // Start Game.
    let players = if session.mode.class.uses_cooperative_setup() {
        session
            .humans
            .iter()
            .filter(|human| !human.is_observer())
            .count()
    } else {
        houses.len()
    };
    ensure!(
        !multiplayer || players + ai_count >= 2,
        "a multiplayer launch needs at least two playing participants"
    );
    // A single-player launch whose one human watches plays the AI against
    // each other.
    ensure!(
        multiplayer || players > 0 || ai_count >= 2,
        "a spectator's single-player launch needs at least two AI players"
    );
    // Up to eight houses keep distinct colours. Past eight the launcher
    // decides: this reader runs before the rules' colour list is known, and
    // VERA's rooms keep colours apart while their list covers every player
    // (`network_color_in_use`).
    let colors: Vec<_> = houses
        .iter()
        .map(|slot| slot.color_index)
        .chain(
            session
                .opponents
                .iter()
                .map(|opponent| opponent.color_index),
        )
        .collect();
    if colors.len() <= SKIRMISH_PLAYER_SLOT_COUNT {
        let mut used = [false; COLOR_SLOTS];
        for &index in &colors {
            ensure!(
                !std::mem::replace(&mut used[usize::from(index)], true),
                "duplicate player color {index}"
            );
        }
    }
    let playing_teams: Vec<_> = houses
        .iter()
        .map(|slot| slot.team)
        .chain(session.opponents.iter().map(|opponent| opponent.team))
        .collect();
    validate_mode_teams(&session.mode, &playing_teams)?;
    // The gates network setup's host runs before its assignments: the mode's
    // Start (`validate_setup_start`, vtable+14), then TXT_CANNOT_ALLY.
    let roles: Vec<_> = session
        .humans
        .iter()
        .map(|human| human.role.native_value())
        .collect();
    match session
        .mode
        .class
        .validate_setup_start(session.options.bases, &roles)
    {
        Ok(ModeStartEffect::FreeForAllSourceRoles) => {
            for (source, role) in session.free_for_all_source_roles() {
                session.humans[source].role = role;
            }
        }
        // External Cooperative launches have no campaign progress record to bind partners into.
        Ok(ModeStartEffect::None | ModeStartEffect::CooperativePartners) => {}
        Err(_) => bail!(
            "GameMode={} cannot start with these settings",
            session.mode.id
        ),
    }
    ensure!(!session.all_allied(), "every house is on one team");
    // VERA: bot seats (RFC 0001 6j).
    let bots = bot_seats(ini, &session)?;
    session.set_bot_seats(bots).map_err(anyhow::Error::msg)?;
    Ok(session)
}

/// `[HouseBots] MultiN=<file>` seats the bot module `<file>` of the Bots
/// folder on computer player `MultiN`, and `[HouseBotDigests] MultiN=` gives
/// the SHA-256 of its bytes, which every player's file must have (RFC 0001
/// 6j, docs/en/spawn.md "Bot seats"). The game reads the file when the
/// match loads; this reader runs before it knows the Bots folder, so the
/// digest is required.
fn bot_seats(ini: &IniFile, session: &SkirmishLaunchSession) -> Result<Vec<BotSeat>> {
    let bots = ini.section_or_empty("HouseBots");
    let digests = ini.section_or_empty("HouseBotDigests");
    for key in bots.keys().chain(digests.keys()) {
        ensure!(
            // Exact case, as the readers below look keys up.
            session
                .opponents
                .iter()
                .any(|opponent| key == format!("Multi{}", opponent.raw_slot_index + 1)),
            "[HouseBots] {key} is not a computer player"
        );
        ensure!(
            bots.is_present(key) && digests.is_present(key),
            "{key} needs both [HouseBots] and [HouseBotDigests]"
        );
    }
    session
        .opponents
        .iter()
        .filter_map(|opponent| {
            let key = format!("Multi{}", opponent.raw_slot_index + 1);
            bots.is_present(&key).then(|| {
                Ok(BotSeat {
                    raw_slot_index: opponent.raw_slot_index,
                    file: text(bots, &key)?,
                    sha256: text(digests, &key)?.to_ascii_lowercase(),
                    policy: Default::default(),
                })
            })
        })
        .collect()
}

/// The largest `Side=` Country index a game reads (`--probe` lists them);
/// `ares` is whether it is read the Ares way (`RuleSet::ares_form`).
pub const fn max_spawn_country_index(ares: bool) -> i32 {
    // The client resolves Random and writes the actual Country array index,
    // not a Side or display-list index. Stock menu4E3A91 caps it at9; Ares's
    // replacement4E3A6A ->1001E2C0 retains Country+B8 without that cap.
    // The shared launch owner validates allocation again after scenario Rules
    // reset; this early reader only admits its canonical identity width.
    if ares { u16::MAX as i32 } else { 9 }
}

/// The largest campaign `Side=` a game reads: stock's two campaign sides, or
/// a byte when it is read the Ares way.
const fn max_campaign_side(ares: bool) -> i32 {
    if ares { u8::MAX as i32 } else { 1 }
}

/// The largest `Color=` value this build reads (see [`color`]): YR's eight
/// priorities and VERA's extra lobby colours after the observer's.
pub const fn max_spawn_color_index() -> i32 {
    FIRST_EXTRA_PRIORITY as i32 + MAX_EXTRA_COLORS as i32 - 1
}

fn country(section: &IniSection, key: &str) -> Result<LaunchCountry> {
    // The widest any game reads; see `SpawnRequest::check_country_limits`.
    let index = ranged(section, key, -1, 0, max_spawn_country_index(true))?;
    Ok(LaunchCountry::from_country_index(index as u32))
}

/// Colour slots this reader admits, one per byte the spawner can send.
const COLOR_SLOTS: usize = 256;

fn color(section: &IniSection, key: &str, client_colors: Option<u8>) -> Result<u8> {
    if let Some(count) = client_colors {
        // Slot 9 is player index 8 in the client, priority 9 in VERA.
        // Spectators never call this function.
        let index = ranged(section, key, -1, 0, i32::from(count) - 1)? as u8;
        return Ok(index + u8::from(index >= OBSERVER_PRIORITY));
    }
    // A launcher sends YR's eight priorities or VERA's extra lobby colours
    // 9..30, as VERA's own rooms do (`SkirmishColorMode`). This early reader
    // admits the list's whole width; the loaded rules' list resolves the entry,
    // and a priority past it keeps the native pass-through. Priority 8 is the
    // observer's, never a player's.
    let priority = ranged(section, key, -1, 0, max_spawn_color_index())?;
    ensure!(
        priority != i32::from(OBSERVER_PRIORITY),
        "{key}={priority} is the observer's colour, not a player's"
    );
    Ok(priority as u8)
}

/// Who wrote a start already taken: VERA shared control lets humans share one
/// when `shares` (the mode's `shared_start_positions`); an AI shares none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartHolder {
    Human { shares: bool },
    Ai,
}

/// Waypoints below `house_limit`: 0..29 in network rooms, as for one human
/// with a relay, and 0..119 offline; the map decides which exist.
fn start(
    ini: &IniFile,
    raw_slot: usize,
    house_limit: usize,
    holder: StartHolder,
    held: &mut [Option<StartHolder>; SKIRMISH_MAX_SLOT_COUNT],
) -> Result<LaunchStartPosition> {
    let key = format!("Multi{}", raw_slot + 1);
    let value = ranged(
        ini.section_or_empty("SpawnLocations"),
        &key,
        -2,
        -2,
        house_limit as i32 - 1,
    )?;
    if value < 0 {
        return Ok(LaunchStartPosition::Auto);
    }
    let entry = &mut held[value as usize];
    match (*entry, holder) {
        (None, _) => *entry = Some(holder),
        (Some(StartHolder::Human { .. }), StartHolder::Human { shares: true }) => {}
        _ => bail!("duplicate starting waypoint {value}"),
    }
    Ok(LaunchStartPosition::Position(value as u8))
}

/// `[IsSpectator] MultiN`; only humans may set it.
fn spectator(ini: &IniFile, raw_slot: usize) -> Result<bool> {
    boolean(
        ini.section_or_empty("IsSpectator"),
        &format!("Multi{}", raw_slot + 1),
        false,
    )
}

fn validate_house_extensions(ini: &IniFile, raw_slot: usize) -> Result<()> {
    let key = format!("Multi{}", raw_slot + 1);
    ensure!(
        integer(ini.section_or_empty("HandicapDifficulty"), &key, -1)? == -1,
        "per-house HandicapDifficulty is unsupported ({key})"
    );
    ensure!(
        ini.section_or_empty("CreditsFactor").read_double(&key, 1.0) == 1.0,
        "per-house CreditsFactor is unsupported ({key})"
    );
    Ok(())
}

/// `active` holds house slots (MultiN-1); `rows` the matching shared session
/// rows, which name a team so that every participant derives the same value.
/// Houses and team numbers stay below `house_limit`.
fn teams(
    ini: &IniFile,
    active: &[usize],
    rows: &[u8],
    house_limit: usize,
) -> Result<Vec<LaunchTeam>> {
    const KEYS: [&str; 8] = [
        "HouseAllyOne",
        "HouseAllyTwo",
        "HouseAllyThree",
        "HouseAllyFour",
        "HouseAllyFive",
        "HouseAllySix",
        "HouseAllySeven",
        "HouseAllyEight",
    ];
    let legacy = (0..house_limit).any(|slot| {
        ini.section(&format!("Multi{}_Alliances", slot + 1))
            .is_some()
    });
    if let Some(section) = ini.section("HouseTeams") {
        // VERA form: one shared team number per team is complete and
        // symmetric by construction.
        ensure!(
            !legacy,
            "[HouseTeams] cannot be combined with [MultiN_Alliances]"
        );
        for slot in 0..house_limit {
            let key = format!("Multi{}", slot + 1);
            ensure!(
                active.contains(&slot) || !section.is_present(&key),
                "[HouseTeams] {key} names an inactive house"
            );
        }
        return active
            .iter()
            .map(|slot| {
                let key = format!("Multi{}", slot + 1);
                Ok(if section.is_present(&key) {
                    let last = house_limit as i32 - 1;
                    LaunchTeam::Team(ranged(section, &key, -1, 0, last)? as u8)
                } else {
                    LaunchTeam::None
                })
            })
            .collect();
    }
    // Spawner alliances name houses 1..8 only.
    for slot in SKIRMISH_PLAYER_SLOT_COUNT..house_limit {
        ensure!(
            ini.section(&format!("Multi{}_Alliances", slot + 1))
                .is_none(),
            "[Multi{}_Alliances] is beyond the eight legacy houses; use [HouseTeams]",
            slot + 1
        );
    }
    let mut allies = vec![[false; SKIRMISH_MAX_SLOT_COUNT]; house_limit];
    for raw_slot in 0..house_limit {
        allies[raw_slot][raw_slot] = true;
    }
    for raw_slot in 0..SKIRMISH_PLAYER_SLOT_COUNT {
        let section = ini.section_or_empty(&format!("Multi{}_Alliances", raw_slot + 1));
        for key in KEYS {
            let target = ranged(section, key, -1, -1, 7)?;
            if target < 0 {
                continue;
            }
            ensure!(
                active.contains(&raw_slot) && active.contains(&(target as usize)),
                "alliance references an inactive house"
            );
            allies[raw_slot][target as usize] = true;
        }
    }
    // LaunchTeam represents disjoint complete symmetric sets, not arbitrary
    // directed Spawner alliances. Reject lossy conversions at the boundary.
    for &left in active {
        for &right in active {
            ensure!(
                allies[left][right] == allies[right][left],
                "asymmetric alliances are unsupported"
            );
            if allies[left][right] {
                ensure!(
                    active
                        .iter()
                        .all(|&third| allies[left][third] == allies[right][third]),
                    "overlapping non-team alliances are unsupported"
                );
            }
        }
    }
    Ok(active
        .iter()
        .map(|&slot| {
            if active.iter().filter(|&&other| allies[slot][other]).count() > 1 {
                LaunchTeam::Team(
                    active
                        .iter()
                        .zip(rows)
                        .filter(|&(&other, _)| allies[slot][other])
                        .map(|(_, &row)| row)
                        .min()
                        .expect("self ally"),
                )
            } else {
                LaunchTeam::None
            }
        })
        .collect())
}

fn source_index(section: &IniSection, player_count: usize) -> Result<usize> {
    ensure!(
        section.is_present("SourceIndex"),
        "[{}] SourceIndex is required in multiplayer",
        section.name
    );
    Ok(ranged(section, "SourceIndex", -1, 0, player_count as i32 - 1)? as usize)
}

fn transport(
    ini: &IniFile,
    settings: &IniSection,
    session: &SkirmishLaunchSession,
) -> Result<SpawnTransport> {
    let player_count = session.humans.len();
    if let Some(relay) = ini.section("Relay") {
        let address = text(relay, "Address")?
            .parse::<SocketAddr>()
            .ok()
            .and_then(direct_target)
            .ok_or_else(|| anyhow!("[Relay] Address must name one host and port"))?;
        let match_id = text(relay, "MatchId")?;
        let player_id = text(relay, "PlayerId")?;
        let ticket = text(relay, "Ticket")?;
        // docs/en/spawn.md "Watching": a watch ticket makes this game a watcher
        // of the match, nothing else does.
        let watch = crate::app::shell_wol::relay_ticket_is_watch(&ticket);
        let grant = if watch {
            // A watcher joins one relay, never a federation, and is no
            // returning player.
            ensure!(
                !relay.is_present("Federation"),
                "[Relay] Federation cannot go with a watch ticket"
            );
            ensure!(
                !relay.is_present("ResumePings") && !relay.is_present("ResumeCursor"),
                "[Relay] ResumePings and ResumeCursor cannot go with a watch ticket"
            );
            ensure!(
                !relay.is_present("BackToRoom"),
                "[Relay] BackToRoom cannot go with a watch ticket"
            );
            ensure!(
                !relay.is_present("LeaveKeepsPlace"),
                "[Relay] LeaveKeepsPlace cannot go with a watch ticket"
            );
            // The lobby's watch decoder checks the ticket's and certificate's
            // match and the key widths; a watch ticket names no source.
            crate::app::shell_wol::decode_external_watch_grant(
                address,
                ticket,
                text(relay, "PacketKey")?,
                text(relay, "PayloadKey")?,
                text(relay, "OrderingCertificate")?,
                &match_id,
            )
        } else {
            // The lobby's decoder checks the ticket's match, player and source
            // (RelayGrant.source_index is SourceIndex) and the key widths.
            crate::app::shell_wol::decode_external_relay_grant(
                address,
                ticket,
                text(relay, "PacketKey")?,
                text(relay, "PayloadKey")?,
                text(relay, "OrderingCertificate")?,
                // RelayGrant.federation: present when the service homes the
                // match on several regional relays.
                relay
                    .is_present("Federation")
                    .then(|| text(relay, "Federation"))
                    .transpose()?,
                session.local_player_index as u8,
                &match_id,
                &player_id,
            )
        }
        .context("invalid [Relay] grant")?;
        let certificate = crate::net::udp::OrderingCertificate::parse(&grant.ordering_certificate)
            .map_err(|_| anyhow!("invalid [Relay] OrderingCertificate"))?;
        ensure!(
            certificate.sources_mask == (1u32 << player_count) - 1,
            "[Relay] OrderingCertificate roster does not match PlayerCount={player_count}"
        );
        // The lobby derives this clock from the native PreCalcFrameRate
        // rows plus VERA's 90-tick preset.
        let game_speed = crate::net::lockstep::game_speed_for_frame_rate(certificate.tick_hz)
            .with_context(|| {
                format!(
                    "[Relay] OrderingCertificate clock {} Hz is not a launch speed",
                    certificate.tick_hz
                )
            })?;
        let token = text(relay, "Token")?;
        ensure!(
            token.bytes().all(|byte| byte.is_ascii_graphic()),
            "[Relay] Token must be visible ASCII"
        );
        let admission_timeout = ranged(
            relay,
            "AdmissionTimeout",
            crate::app::shell_wol::live_service::RELAY_ADMISSION_TIMEOUT.as_secs() as i32,
            30,
            180,
        )?;
        let resume = relay
            .is_present("ResumePings")
            .then(|| relay_resume(relay, player_count))
            .transpose()?;
        // A returning process reads from its ResumeCursor instead.
        let cursor = if relay.is_present("Cursor") {
            ensure!(
                !relay.is_present("ResumeCursor"),
                "[Relay] Cursor cannot go with ResumeCursor"
            );
            text(relay, "Cursor")?
                .parse::<u64>()
                .map_err(|_| anyhow!("[Relay] Cursor must be a whole number"))?
        } else {
            0
        };
        let back_to_room = boolean(relay, "BackToRoom", false)?;
        let leave_keeps_place = boolean(relay, "LeaveKeepsPlace", false)?;
        return Ok(SpawnTransport::Relay(RelaySpawn {
            address,
            match_id,
            player_id,
            grant,
            service_url: service_origin(&text(relay, "ServiceUrl")?)?,
            gateway_url: relay
                .is_present("GatewayUrl")
                .then(|| gateway_origin(&text(relay, "GatewayUrl")?))
                .transpose()?,
            token,
            watch,
            game_speed,
            admission_timeout: crate::util::time::Duration::from_secs(admission_timeout as u64),
            resume,
            cursor,
            back_to_room,
            leave_keeps_place,
            room: None,
        }));
    }
    let mut peers = vec![None; player_count];
    for house in 1..player_count {
        let section = ini
            .section(&format!("Other{house}"))
            .expect("validated human section");
        let ip = text(section, "Ip")?;
        let endpoint = parse_direct_peer_endpoint(&ip, port(section)?)
            .map_err(|()| anyhow!("[{}] Ip must name one host IP address", section.name))?;
        ensure!(
            !peers.contains(&Some(endpoint)),
            "duplicate direct endpoint {endpoint}"
        );
        peers[source_index(section, player_count)?] = Some(endpoint);
    }
    Ok(SpawnTransport::Direct(DirectSpawn {
        local_port: port(settings)?,
        peers,
    }))
}

/// A direct-launch peer's bare address: an IPv4/IPv6 literal, or a link-local
/// IPv6 literal with a decimal scope id such as `fe80::1%3`. IPv4-mapped IPv6
/// is normalized to IPv4 so both ends share the real address family.
fn parse_direct_peer_endpoint(text: &str, port: u16) -> Result<SocketAddr, ()> {
    let address = if let Some((host, scope)) = text.rsplit_once('%') {
        let ip = host.parse::<Ipv6Addr>().map_err(|_| ())?;
        let scope_id = scope.parse::<u32>().map_err(|_| ())?;
        if !ip.is_unicast_link_local() {
            return Err(());
        }
        SocketAddr::V6(SocketAddrV6::new(ip, port, 0, scope_id))
    } else {
        SocketAddr::new(text.parse::<IpAddr>().map_err(|_| ())?, port)
    };
    direct_target(address).ok_or(())
}

fn port(section: &IniSection) -> Result<u16> {
    let default = i32::from(crate::net::udp::DEFAULT_LAN_PORT);
    Ok(ranged(section, "Port", default, 1, i32::from(u16::MAX))? as u16)
}

fn relay_resume(relay: &IniSection, player_count: usize) -> Result<RelayResume> {
    let pings = text(relay, "ResumePings")?
        .split(',')
        .map(|ping| ping.trim().parse::<i32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| anyhow!("[Relay] ResumePings must list whole numbers"))?;
    ensure!(
        pings.len() == player_count,
        "[Relay] ResumePings does not match PlayerCount={player_count}"
    );
    let cursor = text(relay, "ResumeCursor")?
        .parse::<u64>()
        .map_err(|_| anyhow!("[Relay] ResumeCursor must be a whole number"))?;
    Ok(RelayResume { pings, cursor })
}

/// `ServiceUrl` is an origin: HTTPS, or HTTP to a loopback host for
/// development. Returned without a trailing slash.
pub fn service_origin(url: &str) -> Result<String> {
    relay_origin("ServiceUrl", url, "https", "http")
}

fn gateway_origin(url: &str) -> Result<String> {
    relay_origin("GatewayUrl", url, "wss", "ws")
}

fn relay_origin(key: &str, url: &str, secure_scheme: &str, plain_scheme: &str) -> Result<String> {
    let origin = url.strip_suffix('/').unwrap_or(url);
    let (secure, authority) =
        if let Some(authority) = origin.strip_prefix(&format!("{secure_scheme}://")) {
            (true, authority)
        } else if let Some(authority) = origin.strip_prefix(&format!("{plain_scheme}://")) {
            (false, authority)
        } else {
            bail!("[Relay] {key} must be an {secure_scheme}:// origin");
        };
    ensure!(
        !authority.is_empty()
            && authority.bytes().all(|byte| byte.is_ascii_graphic())
            && !authority.contains(['/', '\\', '@', '?', '#']),
        "[Relay] {key} must be an origin without path, query or credentials"
    );
    let host = match authority.rfind(':') {
        Some(colon) if !authority[colon..].contains(']') => &authority[..colon],
        _ => authority,
    };
    ensure!(
        secure
            || host.eq_ignore_ascii_case("localhost")
            || host == "[::1]"
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback()),
        "[Relay] {key} must use {secure_scheme}:// ({plain_scheme}:// only for loopback)"
    );
    Ok(origin.to_owned())
}

/// Addresses and credentials: required, and never silently cut by ReadString.
fn text(section: &IniSection, key: &str) -> Result<String> {
    const LIMIT: usize = 4096;
    let value = section.read_string(key, "", LIMIT + 2);
    ensure!(!value.is_empty(), "[{}] {key} is required", section.name);
    ensure!(value.len() <= LIMIT, "[{}] {key} is too long", section.name);
    Ok(value)
}

fn boolean(section: &IniSection, key: &str, default: bool) -> Result<bool> {
    if !section.is_present(key) {
        return Ok(default);
    }
    section
        .read_bool_value(key)
        .with_context(|| format!("[{}] {key} is not a boolean", section.name))
}

fn ranged(section: &IniSection, key: &str, default: i32, min: i32, max: i32) -> Result<i32> {
    let value = integer(section, key, default)?;
    ensure!(
        (min..=max).contains(&value),
        "[{}] {key}={value} must be in {min}..={max}",
        section.name
    );
    Ok(value)
}

fn integer(section: &IniSection, key: &str, default: i32) -> Result<i32> {
    // Keep the native reader's signed/hex semantics, while refusing malformed
    // external configuration instead of accepting its permissive atoi zero.
    if section.is_present(key)
        && !section.read_string_with(key, 512, false, |_, text| {
            let (digits, radix, maximum) = if let Some(hex) = text.strip_prefix('$') {
                (hex, 16u32, u32::MAX)
            } else if let Some(hex) = text.strip_suffix(['h', 'H']) {
                (hex, 16u32, u32::MAX)
            } else {
                let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
                let maximum = if text.starts_with('-') {
                    0x8000_0000
                } else {
                    0x7fff_ffff
                };
                (digits, 10u32, maximum)
            };
            // Validation only: the shared native reader below remains the
            // value parser. Do not let overflow wrap an invalid slot to zero.
            !digits.is_empty()
                && digits
                    .bytes()
                    .try_fold(0u32, |total, byte| {
                        let digit = (byte as char).to_digit(radix)?;
                        total
                            .checked_mul(radix)?
                            .checked_add(digit)
                            .filter(|value| *value <= maximum)
                    })
                    .is_some()
        })
    {
        bail!("[{}] {key} is not an integer", section.name);
    }
    Ok(section.read_int(key, default))
}

#[cfg(all(test, tests_app_services))]
#[path = "spawn_ini_tests.rs"]
mod tests;

#[cfg(all(test, tests_app_services))]
#[path = "campaign_spawn_tests.rs"]
mod campaign_tests;

#[cfg(all(test, tests_app_services))]
mod phobos_tests {
    use super::*;

    #[test]
    fn settings_phobos_reads_auto_on_off_and_falls_back_to_auto() {
        use crate::util::phobos_launch::PhobosSetting;

        let settings = "[Settings]\nScenario=spawnmap.ini\nPlayerCount=1\nAIPlayers=1\n\
                        GameSpeed=0\nName=Player\nSide=0\nColor=0\nSpecialHouseIsAlly=No\n";
        let ai = "[HouseHandicaps]\nMulti2=1\n[HouseCountries]\nMulti2=1\n[HouseColors]\nMulti2=1\n";
        let absent = SpawnRequest::parse(&format!("{settings}{ai}")).unwrap();
        assert_eq!(absent.phobos_setting, None);

        for (raw, expected) in [
            ("Auto", PhobosSetting::Auto),
            ("On", PhobosSetting::On),
            ("yes", PhobosSetting::On),
            ("Off", PhobosSetting::Off),
            ("0", PhobosSetting::Off),
            ("maybe", PhobosSetting::Auto),
        ] {
            let with_setting = format!("{settings}Phobos={raw}\n{ai}");
            let parsed = SpawnRequest::parse(&with_setting).unwrap();
            assert_eq!(parsed.phobos_setting, Some(expected), "{raw}");
            let readmitted = parsed.admit_loaded_modes(&[]).unwrap();
            assert_eq!(readmitted.phobos_setting, Some(expected), "{raw}");
        }
    }
}
