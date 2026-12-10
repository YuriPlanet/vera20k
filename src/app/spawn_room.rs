//! A launcher's online room (docs/en/spawn.md "Online rooms").
//!
//! `[Relay] Room` names a file beside spawn.ini that holds the room's options
//! as the lobby sent them (`{"official_ruleset": …, "options": …}`,
//! docs/en/lobby-protocol.md). The game then plays the official ruleset the
//! lobby pinned and the room's options whole, whatever spawn.ini's option
//! keys say, under the room's map name, with the room's seats.
//! Its world and its agreement are then an in-game player's, and the probe
//! reports that agreement (`spawn_probe`), so a launcher's players and the
//! in-game lobby's play in one room.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Deserialize;

use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
use crate::map::source::OfficialRulesetCache;
use crate::rules::room_inis::OfficialRuleset;
use crate::skirmish_launch::SkirmishLaunchSession;

/// Larger than the options of a room with every seat taken.
const MAX_ROOM_BYTES: u64 = 256 * 1024;

/// What a launch plays of the room `[Relay] Room` describes.
#[derive(Debug, Clone)]
pub(crate) struct SpawnRoom {
    /// The release the lobby pinned for the room's mode
    /// (docs/en/lobby-protocol.md "Official online rulesets").
    pub(crate) official_ruleset: OfficialRuleset,
    /// The room's launch, which every in-game player's game plays.
    pub(crate) launch: SkirmishLaunchSession,
    /// The room's WOL start terms (`tournament` and `quick_coop`), matching
    /// `watch_started` and in-game WOL's `start_terms` so spawned players and
    /// watchers hash the same world state as in-game WOL players.
    pub(crate) wol_start: crate::app::match_runtime::session::WolStartTerms,
}

#[derive(Deserialize)]
struct RoomFile {
    official_ruleset: OfficialRuleset,
    options: RoomOptions,
    /// Optional room tournament value (`channel.tournament` /
    /// `watch_started.tournament`; 1 for Quick Match / tournament rooms).
    #[serde(default)]
    tournament: i32,
    /// Optional Quick Co-op flag (`watch_started.quick_coop`).
    #[serde(default)]
    quick_coop: bool,
}

#[derive(Deserialize)]
struct RoomOptions {
    launch: SkirmishLaunchSession,
    /// An authored campaign room's record and stock Co-op's `C0` text, only
    /// to refuse their rooms: a launch does not play them.
    #[serde(default)]
    campaign: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    cooperative_campaign: Option<serde::de::IgnoredAny>,
}

impl SpawnRoom {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let bytes = crate::util::file_system::read(path)
            .with_context(|| format!("cannot read room file {}", path.display()))?;
        ensure!(
            bytes.len() as u64 <= MAX_ROOM_BYTES,
            "room file {} is too large",
            path.display()
        );
        Self::parse(&bytes).with_context(|| format!("invalid room file {}", path.display()))
    }

    /// The options are read as an in-game guest reads them, so a room this
    /// build cannot play is refused here, as it would be there.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let room: RoomFile = serde_json::from_slice(bytes)?;
        ensure!(
            room.options.campaign.is_none() && room.options.cooperative_campaign.is_none(),
            "the room plays a campaign, which spawn.ini cannot ask for"
        );
        let launch = room.options.launch;
        let file = launch
            .selected_map_file
            .as_deref()
            .context("the room names no map")?;
        crate::app::shell_network_setup::maps::validate_room_map_name(file)?;
        launch
            .options
            .host_rules
            .personal_rules()
            .map_err(|error| anyhow!("the room's host rules do not read: {error}"))?;
        room.official_ruleset.validate(&launch.mode.override_file)?;
        Ok(Self {
            official_ruleset: room.official_ruleset,
            launch,
            wol_start: crate::app::match_runtime::session::WolStartTerms {
                tournament: room.tournament,
                squad_lists: Default::default(),
                quick_coop: room.quick_coop,
            },
        })
    }

    /// The map's name in the room, which every player's world hashes; `None`
    /// for a random map (`randmap.sed`), whose generated file the launch
    /// names itself.
    pub(crate) fn map_name(&self) -> Option<&str> {
        self.launch
            .selected_map_file
            .as_deref()
            .filter(|file| !crate::map::rmg::is_seed_selection(file))
    }

    /// Play the room in `launch`, the session spawn.ini describes, as an
    /// in-game player's game takes the host's options
    /// (`MatchSession::accept_network_host_setup`): the room's mode settings,
    /// its options whole and its seats. spawn.ini keeps only the local
    /// player's place (SourceIndex) and the map file beside it.
    ///
    /// Every player's world hashes the options. spawn.ini has no keys for
    /// some (the host's rules, the bans, No Harvester Auto-Attack, Teams), and
    /// a launcher may leave out others whose default is not the room's, such
    /// as AIDifficulty. Nor does it hold the room's seats: it numbers people
    /// by SourceIndex and computer players after them, where the room keeps
    /// the rows its host seated everyone on, which every player's start check
    /// binds; and its spectators take colour 0, where the room's take the
    /// observer's, and Houses are built in colour order.
    pub(crate) fn apply(&self, launch: &mut SkirmishLaunchSession) -> Result<()> {
        ensure!(
            self.launch.mode.id == launch.mode.id,
            "[Relay] Room plays GameMode={}, not GameMode={}",
            self.launch.mode.id,
            launch.mode.id
        );
        // `launch` runs the clock of the relay's certificate.
        ensure!(
            self.launch.options.game_speed == launch.options.game_speed,
            "[Relay] Room plays GameSpeed={}, not the relay clock's GameSpeed={}",
            self.launch.options.game_speed,
            launch.options.game_speed
        );
        // The lobby starts the room's people in its order, and SourceIndex
        // is a place in it (docs/en/lobby-protocol.md, `game_started`).
        let names = |launch: &SkirmishLaunchSession| {
            let names: Vec<_> = launch
                .humans
                .iter()
                .map(|human| human.name.as_str())
                .collect();
            names.join(", ")
        };
        ensure!(
            launch.humans.len() == self.launch.humans.len()
                && launch
                    .humans
                    .iter()
                    .zip(&self.launch.humans)
                    .all(|(ours, room)| ours.name.eq_ignore_ascii_case(&room.name)),
            "[Relay] Room seats {}, not spawn.ini's {} by SourceIndex",
            names(&self.launch),
            names(launch)
        );
        // Its host settles every Random choice before the start, and a start
        // that left one is refused, as an in-game player's is
        // (`MatchLaunchDescriptor::from_resolved`); this names the seat.
        let chance = |country: bool, color: bool| {
            (country || color).then_some(if country { "country" } else { "colour" })
        };
        for human in &self.launch.humans {
            if let Some(choice) = chance(human.slot.country_random, human.slot.color_random) {
                bail!("[Relay] Room leaves {}'s {choice} to chance", human.name);
            }
        }
        for (index, ai) in self.launch.opponents.iter().enumerate() {
            if let Some(choice) = chance(ai.country_random, ai.color_random) {
                bail!(
                    "[Relay] Room leaves computer player {}'s {choice} to chance",
                    index + 1
                );
            }
        }
        let mut mode = if self.official_ruleset.is_ra2() {
            crate::skirmish_launch::SkirmishLaunchMode::stock_ra2(launch.mode.id).with_context(
                || {
                    format!(
                        "[Relay] Room plays classic Red Alert 2 GameMode={}, which has no stock row",
                        launch.mode.id
                    )
                },
            )?
        } else {
            launch.mode.clone()
        };
        self.official_ruleset.validate(&mode.override_file)?;
        // An in-game player takes them as `MatchSession::apply_published_mode`.
        mode.apply_official_settings(&self.launch.mode);
        // VERA: bot seats (RFC 0001 6j) are the room's, as its seats are. A
        // spawn.ini may leave `[HouseBots]` out; one that names bots names
        // the room's, computer player by computer player.
        let bots = |launch: &SkirmishLaunchSession| {
            let bots: Vec<_> = launch
                .bot_houses()
                .into_iter()
                .map(|(seat, house)| format!("{house} {} ({})", seat.file, seat.sha256))
                .collect();
            if bots.is_empty() {
                "none".to_owned()
            } else {
                bots.join(", ")
            }
        };
        ensure!(
            launch.bot_seats().is_empty() || bots(launch) == bots(&self.launch),
            "[Relay] Room seats the bots {}, not spawn.ini's [HouseBots] {}",
            bots(&self.launch),
            bots(launch)
        );
        let local_player_index = launch.local_player_index;
        let selected_map_file = launch.selected_map_file.take();
        *launch = self.launch.clone();
        launch.mode = mode;
        launch.local_player_index = local_player_index;
        launch.selected_map_file = selected_map_file;
        // Its Houses follow those seats, as a guest's do.
        launch.use_live_house_rows();
        Ok(())
    }
}

/// The folder official ruleset downloads are kept in, beside the game's
/// settings: the in-game lobby's and the probe's.
pub(crate) fn official_rules_cache(
    config: Option<&crate::util::config::GameConfig>,
) -> Option<PathBuf> {
    config.map(|config| config.paths.settings_dir().join("OfficialRules"))
}

/// Select `pin` for the room `session` holds, then take its files from this
/// installation, else from the `cache` a download filled. False when neither
/// holds them.
pub(crate) fn take_official_rules(
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    cache: Option<&Path>,
    pin: OfficialRuleset,
) -> Result<bool> {
    session.select_official_ruleset(pin.clone())?;
    let mode = session
        .network_setup()
        .context("no room setup")?
        .mode
        .override_file
        .clone();
    let pack = match process_assets.local_official_pack(&pin, &mode)? {
        Some(pack) => Some(pack),
        None => cache.and_then(|cache| pin.cached_pack(cache, &mode)),
    };
    let Some(pack) = pack else {
        return Ok(false);
    };
    session.accept_room_inis(Arc::new(pack))?;
    Ok(true)
}

/// Download `pin`'s files from the lobby at `service_url` (`GET
/// /v1/rulesets/<version>/<sha256>`, 32 KiB at a time), verify them as the
/// in-game lobby does and keep them in `cache`.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn download_official_rules(
    service_url: &str,
    pin: &OfficialRuleset,
    mode: &str,
    cache: Option<&Path>,
) -> Result<crate::rules::room_inis::RoomIniPack> {
    use base64::Engine as _;
    use std::io::Read as _;

    /// The lobby's chunk (`MAP_CHUNK_BYTES`).
    const CHUNK_BYTES: usize = 32 * 1024;
    /// Its JSON, with the bytes in base64.
    const MAX_REPLY_BYTES: u64 = 64 * 1024;
    const ATTEMPTS: usize = 3;

    #[derive(Deserialize)]
    struct Chunk {
        digest: String,
        byte_length: usize,
        offset: usize,
        data: String,
        complete: bool,
    }

    pin.validate(mode)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(service_url.starts_with("https://"))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(12)))
        .build()
        .into();
    let fetch = |offset: usize| -> Result<Vec<u8>> {
        let url = format!(
            "{service_url}/v1/rulesets/{}/{}?offset={offset}",
            pin.version, pin.source_sha256
        );
        let mut response = agent
            .get(&url)
            .header(
                "User-Agent",
                concat!("VERA20k/", env!("CARGO_PKG_VERSION"), " probe"),
            )
            .call()
            .context("the lobby did not answer")?;
        let status = response.status().as_u16();
        ensure!(status == 200, "the lobby answered {status}");
        let mut reply = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_REPLY_BYTES + 1)
            .read_to_end(&mut reply)?;
        ensure!(
            reply.len() as u64 <= MAX_REPLY_BYTES,
            "the lobby's answer is too long"
        );
        let chunk: Chunk = serde_json::from_slice(&reply)?;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(chunk.data.as_bytes())
            .context("the lobby's answer is not base64url")?;
        let end = offset + bytes.len();
        ensure!(
            chunk.digest == pin.source_sha256
                && chunk.byte_length == pin.byte_length
                && chunk.offset == offset
                && !bytes.is_empty()
                && bytes.len() <= CHUNK_BYTES
                && end <= pin.byte_length
                && chunk.complete == (end == pin.byte_length),
            "the lobby's answer is not the requested part"
        );
        Ok(bytes)
    };
    let mut bytes = Vec::with_capacity(pin.byte_length);
    while bytes.len() < pin.byte_length {
        let mut attempt = 0;
        let chunk = loop {
            attempt += 1;
            match fetch(bytes.len()) {
                Ok(chunk) => break chunk,
                Err(error) if attempt < ATTEMPTS => {
                    log::warn!("Official rules download: {error:#}; trying again");
                }
                Err(error) => {
                    return Err(
                        error.context(format!("could not download official rules {}", pin.version))
                    );
                }
            }
        };
        bytes.extend_from_slice(&chunk);
    }
    pin.verify_and_cache_download(&bytes, mode, cache)
}

/// A browser page has no room file to probe (`web.rs` passes none).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) fn download_official_rules(
    _service_url: &str,
    pin: &OfficialRuleset,
    _mode: &str,
    _cache: Option<&Path>,
) -> Result<crate::rules::room_inis::RoomIniPack> {
    anyhow::bail!(
        "the browser probe fetches no official rules {}",
        pin.version
    )
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(crate::test_fixture::text(
            "tests/fixtures/lobby/official_ruleset.json",
        ))
        .unwrap()
    }

    /// A room's options as the lobby sends them: the example launch, with
    /// what a host can set that spawn.ini has no keys for.
    fn room_json() -> serde_json::Value {
        let launch: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let mut launch = launch["launch"].clone();
        launch["options"]["host_rules"] =
            serde_json::json!({"terrain_deformation": true, "superweapon_limit": 2});
        launch["options"]["no_harvester_auto_attack"] = true.into();
        launch["options"]["bans"] =
            serde_json::json!({"yuri": true, "france": false, "spy": true, "stolen_tech": false});
        serde_json::json!({
            "official_ruleset": fixture()["pin"],
            "revision": 7,
            "options": {"launch": launch, "map_metadata": {"ignored": true}},
        })
    }

    #[test]
    fn a_room_file_plays_the_rooms_options_whole() {
        let room = SpawnRoom::parse(room_json().to_string().as_bytes()).unwrap();
        assert_eq!(room.official_ruleset.version, "test-yr-1");
        assert_eq!(room.map_name(), Some("XMP03T4.MAP"));
        assert!(!room.official_ruleset.is_ra2());
        let mut launch = room.launch.clone();
        launch.options.host_rules = Default::default();
        launch.options.no_harvester_auto_attack = false;
        launch.options.bans = Default::default();
        // spawn.ini's default when a launcher writes no AIDifficulty.
        launch.options.default_ai_difficulty = 1;
        launch.mode.must_ally = true;
        room.apply(&mut launch).unwrap();
        assert!(launch.options.host_rules.terrain_deformation);
        assert_eq!(launch.options.host_rules.superweapon_limit, 2);
        assert!(launch.options.no_harvester_auto_attack);
        assert!(launch.options.bans.yuri && launch.options.bans.spy);
        assert_eq!(launch.options.default_ai_difficulty, 0);
        assert_eq!(launch.options, room.launch.options);
        assert!(!launch.mode.must_ally, "the room's mode settings play");

        let mut other_mode = room.launch.clone();
        other_mode.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(6).unwrap();
        let error = room.apply(&mut other_mode).unwrap_err().to_string();
        assert!(error.contains("GameMode=1, not GameMode=6"), "{error}");

        let mut other_clock = room.launch.clone();
        other_clock.options.game_speed = 3;
        let error = room.apply(&mut other_clock).unwrap_err().to_string();
        assert!(
            error.contains("GameSpeed=1, not the relay clock's GameSpeed=3"),
            "{error}"
        );
    }

    #[test]
    fn a_random_map_room_keeps_the_launch_files_name() {
        let mut json = room_json();
        json["options"]["launch"]["selected_map_file"] = "randmap.sed".into();
        let room = SpawnRoom::parse(json.to_string().as_bytes()).unwrap();
        assert_eq!(room.map_name(), None);
    }

    #[test]
    fn a_room_this_build_cannot_play_is_refused() {
        let refused = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut json = room_json();
            edit(&mut json);
            SpawnRoom::parse(json.to_string().as_bytes()).is_err()
        };
        // Options from a newer game than this one.
        assert!(refused(&|json| {
            json["options"]["launch"]["options"]["newer_switch"] = true.into();
        }));
        assert!(refused(&|json| {
            json["options"]["launch"]["options"]["host_rules"]["newer_rule"] = true.into();
        }));
        // A pin that is not this mode's.
        assert!(refused(&|json| {
            json["official_ruleset"]["files"][3]["name"] = "mpduelmd.ini".into();
        }));
        assert!(refused(&|json| {
            json["options"]["launch"]["selected_map_file"] = "../escape.map".into();
        }));
        assert!(refused(&|json| {
            json["options"]["launch"]["selected_map_file"] = serde_json::Value::Null;
        }));
        assert!(refused(&|json| {
            json.as_object_mut().unwrap().remove("official_ruleset");
        }));
        // A campaign room: an authored one, or stock Co-op.
        assert!(refused(&|json| {
            json["options"]["campaign"] = serde_json::json!({"id": "authored"});
        }));
        assert!(refused(&|json| {
            json["options"]["cooperative_campaign"] = "C0,1,2".into();
        }));
        assert!(!refused(&|json| {
            json["options"]["cooperative_campaign"] = serde_json::Value::Null;
        }));
    }

    /// A room's seats as an in-game host leaves them at the start: it added a
    /// computer player (row 1) before Guest joined (row 2), and Watcher sits
    /// on the first row past the map's four starts with the observer's
    /// colour.
    fn seated_room_json() -> serde_json::Value {
        let mut json = room_json();
        let launch = &mut json["options"]["launch"];
        let player = |name: &str, row: u8, color: u8, country: u8| {
            serde_json::json!({
                "name": name, "raw_slot_index": row, "role": {"Player": {"group": 0}},
                "slot": {"color_index": color, "color_random": false, "country": country,
                         "country_random": false, "start_position": "Auto", "team": "None"},
            })
        };
        let mut watcher = player("Watcher", 4, 8, 0);
        watcher["role"] = "Observer".into();
        launch["humans"] =
            serde_json::json!([player("Host", 0, 2, 0), player("Guest", 2, 5, 5), watcher]);
        launch["opponents"][0]["raw_slot_index"] = 1.into();
        launch["opponents"][0]["start_position"] = "Auto".into();
        json
    }

    /// The session a launcher's spawn.ini gives seat `local` of that room
    /// (`cncnet_spawn`): people on their SourceIndex, the computer player
    /// after them, and the spectator on colour 0.
    fn spawned_seats(room: &SpawnRoom, local: usize) -> SkirmishLaunchSession {
        let mut humans = room.launch.humans.clone();
        for (source, human) in humans.iter_mut().enumerate() {
            human.raw_slot_index = Some(source as u8);
            if human.is_observer() {
                human.slot.color_index = 0;
            }
        }
        let mut opponents = room.launch.opponents.clone();
        opponents[0].raw_slot_index = humans.len() as u8;
        SkirmishLaunchSession::from_rows(
            room.launch.mode.clone(),
            Some("spawnmap.ini".into()),
            humans,
            local,
            opponents,
            room.launch.options.clone(),
        )
    }

    /// The setup a launcher's game in seat `local` starts from: its spawn.ini
    /// session, with the room applied or not, as the launch accepts it
    /// (`shell_network_setup::accept_external_session`).
    fn launcher_setup(room: &SpawnRoom, local: usize, apply: bool) -> SkirmishLaunchSession {
        let mut launch = spawned_seats(room, local);
        if apply {
            room.apply(&mut launch).unwrap();
        }
        let mut session = MatchSession::default();
        crate::app::shell_network_setup::accept_external_session(
            &mut session,
            launch,
            crate::app::match_runtime::session::NetworkReturnContext::Wol,
        )
        .unwrap();
        session.network_setup().unwrap().clone()
    }

    /// The setup an in-game player in seat `local` of that room starts from:
    /// it joined, then took the host's options
    /// (`MatchSession::accept_network_host_setup`).
    fn in_game_setup(room: &SpawnRoom, local: usize) -> SkirmishLaunchSession {
        use crate::app::match_runtime::session::{NetworkReturnContext, NetworkVacancy};
        let mut launch = room.launch.clone();
        launch.local_player_index = local;
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch.clone(), false, None, true)
            .unwrap();
        session
            .accept_network_host_setup(launch, [NetworkVacancy::Open; 8], 4, None, false)
            .unwrap();
        session.network_setup().unwrap().clone()
    }

    /// A launcher's game plays the seats an in-game player's game plays,
    /// whichever seat it holds: the start check binds each person's row to
    /// its House, and the Houses are built in colour order.
    #[test]
    fn a_launch_plays_the_rooms_seats() {
        let room = SpawnRoom::parse(seated_room_json().to_string().as_bytes()).unwrap();
        for local in 0..room.launch.humans.len() {
            let in_game = in_game_setup(&room, local);
            let mut unapplied = launcher_setup(&room, local, false);
            unapplied.selected_map_file = in_game.selected_map_file.clone();
            assert_ne!(unapplied, in_game, "spawn.ini numbers its own rows");

            let mut launch = launcher_setup(&room, local, true);
            assert_eq!(launch.local_player_index, local);
            assert_eq!(launch.selected_map_file.as_deref(), Some("spawnmap.ini"));
            // The launch's map file plays under the room's map name
            // (`shell_network_setup::install_external_setup`).
            launch.selected_map_file = in_game.selected_map_file.clone();
            assert_eq!(launch, in_game);

            let rows: Vec<_> = launch
                .humans
                .iter()
                .map(|human| human.raw_slot_index)
                .collect();
            assert_eq!(rows, [Some(0), Some(2), Some(4)]);
            assert_eq!(launch.opponents[0].raw_slot_index, 1);
            let first = launch.pre_fill_house_roster().human_nodes()[0];
            assert_eq!(
                (first.priority, first.observer),
                (2, false),
                "Host's House first"
            );
        }
    }

    /// The room's people must be spawn.ini's, in SourceIndex order, and the
    /// room's host must have settled its Random choices.
    #[test]
    fn a_room_seating_other_players_is_refused() {
        let room = SpawnRoom::parse(seated_room_json().to_string().as_bytes()).unwrap();
        let mut renamed = spawned_seats(&room, 1);
        renamed.humans[1].name = "Someone".into();
        let error = room.apply(&mut renamed).unwrap_err().to_string();
        assert!(
            error.contains("Room seats Host, Guest, Watcher, not spawn.ini's"),
            "{error}"
        );
        let mut reordered = spawned_seats(&room, 1);
        reordered.humans.swap(0, 1);
        assert!(room.apply(&mut reordered).is_err());
        let mut fewer = spawned_seats(&room, 1);
        fewer.humans.pop();
        assert!(room.apply(&mut fewer).is_err());
        let mut case = spawned_seats(&room, 1);
        case.humans[1].name = "GUEST".into();
        room.apply(&mut case)
            .expect("names compare as spawn.ini's do, ignoring case");
        assert_eq!(case.humans[1].name, "Guest", "the room's spelling plays");

        let random = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut json = seated_room_json();
            edit(&mut json["options"]["launch"]);
            let room = SpawnRoom::parse(json.to_string().as_bytes()).unwrap();
            room.apply(&mut spawned_seats(&room, 1))
                .unwrap_err()
                .to_string()
        };
        let error = random(&|launch| launch["opponents"][0]["country_random"] = true.into());
        assert!(
            error.contains("Room leaves computer player 1's country to chance"),
            "{error}"
        );
        let error = random(&|launch| launch["humans"][1]["slot"]["color_random"] = true.into());
        assert!(
            error.contains("Room leaves Guest's colour to chance"),
            "{error}"
        );
    }

    /// A room with Teams set may start a computer player on a start another
    /// player holds, beside them. spawn.ini gives it a start of its own, and
    /// the room's seat replaces it.
    #[test]
    fn a_teams_room_with_a_computer_player_on_a_held_start_plays() {
        let mut json = room_json();
        json["options"]["launch"]["options"]["teams"] = 2.into();
        json["options"]["launch"]["opponents"][0]["start_position"] =
            serde_json::json!({"Position": 1});
        let room = SpawnRoom::parse(json.to_string().as_bytes()).unwrap();
        assert!(room.launch.shares_bases());
        let mut launch = room.launch.clone();
        launch.opponents[0].start_position = crate::skirmish_launch::LaunchStartPosition::Auto;
        room.apply(&mut launch).unwrap();
        assert_eq!(
            launch.opponents[0].start_position,
            crate::skirmish_launch::LaunchStartPosition::Position(1)
        );
    }

    /// The rulesmd.ini the fixture pin's release ships.
    const OFFICIAL_RULES: &[u8] = concat!(
        "[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=900\n",
        "[Countries]\n0=Americans\n1=French\n",
        "[Americans]\nName=First official\n[French]\nName=Second official\n",
    )
    .as_bytes();

    /// A retail install whose `expandmd01.mix` holds `rules` as rulesmd.ini
    /// beside the pin's other files, opened as the game opens it.
    fn install(
        label: &str,
        rules: &[u8],
    ) -> (
        crate::assets::asset_manager::test_support::TestDirectory,
        ProcessAssets,
    ) {
        use crate::assets::asset_manager::{
            AssetManager, MediaArchiveMode, test_support::audio_test_install,
        };
        let dir = audio_test_install(label);
        std::fs::write(
            dir.path().join("expandmd01.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&[
                ("rulesmd.ini", rules),
                ("artmd.ini", b"[TESTTANK]\nVoxel=yes\n"),
                ("aimd.ini", b"[AI]\nValue=1\n"),
                ("mpbattlemd.ini", b"[General]\nMaximumCheerRate=12\n"),
            ]),
        )
        .unwrap();
        let assets =
            AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        process.initialize_sources_if_needed(&assets).unwrap();
        process.return_from_loading(assets);
        (dir, process)
    }

    /// A launcher's game reads its session from spawn.ini, with no keys for
    /// the room's host rules, and the room file's options over it.
    fn spawned_session(room: &SpawnRoom, apply: bool) -> MatchSession {
        let mut launch = room.launch.clone();
        launch.options.host_rules = Default::default();
        launch.options.no_harvester_auto_attack = false;
        launch.options.bans = Default::default();
        if apply {
            room.apply(&mut launch).unwrap();
        }
        let mut session = MatchSession::default();
        crate::app::shell_network_setup::accept_external_session(
            &mut session,
            launch,
            crate::app::match_runtime::session::NetworkReturnContext::Wol,
        )
        .unwrap();
        session
    }

    /// The lobby starts a room only when its players report one rules
    /// digest, so a launcher's game must reach the one its in-game players do.
    #[test]
    fn a_launchers_game_reports_an_in_game_players_rules_digest() {
        use crate::app::shell_network_setup::agreement;
        let room = SpawnRoom::parse(room_json().to_string().as_bytes()).unwrap();
        let pin = room.official_ruleset.clone();
        let mode = room.launch.mode.override_file.clone();
        let (_dir, mut process) = install("spawn-room-official", OFFICIAL_RULES);

        let mut guest = MatchSession::default();
        guest.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
        guest
            .accept_network_setup(room.launch.clone(), false, None, false)
            .unwrap();
        guest.select_official_ruleset(pin.clone()).unwrap();
        let local = process.local_official_pack(&pin, &mode).unwrap().unwrap();
        guest.accept_room_inis(Arc::new(local)).unwrap();
        let in_game = agreement::local("spawn-room-test", None, &guest, &mut process)
            .unwrap()
            .rules_digest;

        let mut spawned_digest = |apply: bool| {
            let mut session = spawned_session(&room, apply);
            assert!(take_official_rules(&mut session, &process, None, pin.clone()).unwrap());
            agreement::local("spawn-room-test", None, &session, &mut process)
                .unwrap()
                .rules_digest
        };
        assert_eq!(spawned_digest(true), in_game);
        assert_ne!(spawned_digest(false), in_game, "the host's rules count");
    }

    /// An installation without the release's files plays a download the
    /// probe kept, and nothing else.
    #[test]
    fn a_launchers_game_takes_official_rules_a_download_kept() {
        let room = SpawnRoom::parse(room_json().to_string().as_bytes()).unwrap();
        let pin = room.official_ruleset.clone();
        let mode = room.launch.mode.override_file.clone();
        let (_dir, process) = install(
            "spawn-room-patched",
            b"[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=444\n",
        );
        let cache = crate::assets::asset_manager::test_support::TestDirectory::new(
            "spawn-room-official-rules",
        );
        let take = |cache: Option<&Path>| {
            let mut session = spawned_session(&room, true);
            let taken = take_official_rules(&mut session, &process, cache, pin.clone()).unwrap();
            assert_eq!(session.verified_room_inis().is_some(), taken);
            taken
        };
        assert!(!take(None));
        assert!(!take(Some(cache.path())));
        let download = fixture()["pack"].as_str().unwrap().as_bytes().to_vec();
        pin.verify_and_cache_download(&download, &mode, Some(cache.path()))
            .unwrap();
        assert!(take(Some(cache.path())));
    }

    #[test]
    fn a_classic_ra2_room_applies_ra2_stock_mode_over_yr_spawn_mode() {
        let mut json = room_json();
        json["official_ruleset"]["version"] = "ra2-1.006-v1".into();
        json["official_ruleset"]["files"][0]["name"] = "rules.ini".into();
        json["official_ruleset"]["files"][1]["name"] = "art.ini".into();
        json["official_ruleset"]["files"][2]["name"] = "ai.ini".into();
        json["official_ruleset"]["files"][3]["name"] = "mpbattle.ini".into();
        json["options"]["launch"]["mode"]["override_file"] = "MPBattle.ini".into();

        let room = SpawnRoom::parse(json.to_string().as_bytes()).unwrap();
        assert!(room.official_ruleset.is_ra2());

        let mut launch = room.launch.clone();
        launch.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(1).unwrap();
        assert_eq!(launch.mode.override_file, "MPBattleMD.ini");
        room.apply(&mut launch).unwrap();
        assert_eq!(launch.mode.override_file, "MPBattle.ini");
    }

    #[test]
    fn room_file_defaults_and_reads_wol_start_terms() {
        let base = SpawnRoom::parse(room_json().to_string().as_bytes()).unwrap();
        assert_eq!(
            base.wol_start,
            crate::app::match_runtime::session::WolStartTerms::default()
        );

        let mut qm = room_json();
        qm["tournament"] = 1.into();
        let qm_room = SpawnRoom::parse(qm.to_string().as_bytes()).unwrap();
        assert_eq!(qm_room.wol_start.tournament, 1);
        assert!(!qm_room.wol_start.quick_coop);
        assert_eq!(qm_room.wol_start.squad_lists, [Vec::<String>::new(), Vec::new()]);

        let mut coop = room_json();
        coop["quick_coop"] = true.into();
        let coop_room = SpawnRoom::parse(coop.to_string().as_bytes()).unwrap();
        assert_eq!(coop_room.wol_start.tournament, 0);
        assert!(coop_room.wol_start.quick_coop);
    }
}
