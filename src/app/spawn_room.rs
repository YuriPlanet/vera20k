//! A launcher's online room (docs/en/spawn.md "Online rooms").
//!
//! `[Relay] Room` names a file beside spawn.ini that holds the room's options
//! as the lobby sent them (`{"official_ruleset": …, "options": …}`,
//! docs/en/lobby-protocol.md). The game then plays the official ruleset the
//! lobby pinned and the room's options whole, whatever spawn.ini's option
//! keys say, under the room's map name.
//! Its world and its agreement are then an in-game player's, and the probe
//! reports that agreement (`spawn_probe`), so a launcher's players and the
//! in-game lobby's play in one room.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;

use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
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
}

#[derive(Deserialize)]
struct RoomFile {
    official_ruleset: OfficialRuleset,
    options: RoomOptions,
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
        ensure!(
            !computer_player_shares_a_start(&launch),
            "the room starts a computer player beside another player on one start, \
             which spawn.ini cannot ask for"
        );
        Ok(Self {
            official_ruleset: room.official_ruleset,
            launch,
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

    /// Play the room in `launch`, the session spawn.ini describes: its mode
    /// settings, and its options whole, as an in-game player's game takes
    /// them (`MatchSession::accept_network_host_setup`). Every player's world
    /// hashes the options. spawn.ini has no keys for some (the host's rules,
    /// the bans, No Harvester Auto-Attack, Teams), and a launcher may leave
    /// out others whose default is not the room's, such as AIDifficulty.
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
        self.official_ruleset.validate(&launch.mode.override_file)?;
        // An in-game player takes them as `MatchSession::apply_published_mode`.
        launch.mode.apply_official_settings(&self.launch.mode);
        launch.options = self.launch.options.clone();
        Ok(())
    }
}

/// True when the room shares bases and a computer player asks for a start
/// another House asks for too. Every in-game player's game starts it beside
/// that House (`SkirmishLaunchSession::shares_bases`), while spawn.ini gives
/// each computer player a start of its own, so a launch could not share
/// their world and the relay would refuse it at the start.
fn computer_player_shares_a_start(launch: &SkirmishLaunchSession) -> bool {
    use crate::skirmish_launch::LaunchStartPosition;
    if !launch.shares_bases() {
        return false;
    }
    let mut held: std::collections::BTreeSet<u8> = launch
        .humans
        .iter()
        .filter(|human| !human.is_observer())
        .filter_map(|human| match human.slot.start_position {
            LaunchStartPosition::Position(start) => Some(start),
            _ => None,
        })
        .collect();
    launch.opponents.iter().any(|ai| match ai.start_position {
        LaunchStartPosition::Position(start) => !held.insert(start),
        _ => false,
    })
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

    /// A room with Teams set starts a computer player whose start another
    /// player holds beside them, which spawn.ini cannot ask for: the launch
    /// is refused at once, not by the relay at the start.
    #[test]
    fn a_teams_room_with_a_computer_player_on_a_held_start_is_refused() {
        let mut json = room_json();
        json["options"]["launch"]["options"]["teams"] = 2.into();
        SpawnRoom::parse(json.to_string().as_bytes()).expect("each House on its own start");
        json["options"]["launch"]["opponents"][0]["start_position"] =
            serde_json::json!({"Position": 1});
        let error = SpawnRoom::parse(json.to_string().as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains("computer player beside"), "{error}");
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
        let in_game = agreement::local(None, &guest, &mut process)
            .unwrap()
            .rules_digest;

        let mut spawned_digest = |apply: bool| {
            let mut session = spawned_session(&room, apply);
            assert!(take_official_rules(&mut session, &process, None, pin.clone()).unwrap());
            agreement::local(None, &session, &mut process)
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
}
