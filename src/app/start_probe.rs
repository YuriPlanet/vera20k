//! VERA-only: what a launcher's match start would certify of this game, read
//! without starting the match (docs/en/spawn.md, "Start probe"), and which
//! game-folder art files change it from the original game's ("Art check").
//!
//! A match start certifies its build, its rules and what its simulation took
//! from picture and model files (`lan_service::install_gameplay`,
//! `net::live_commands::StartupAgreement`). A room that compares only the
//! probe's `rules_digest` lets through games whose starts then differ: the
//! start reads the map, the mode's and map's Ares, Kratos, Phobos and NPatch
//! keys and the bound art, which that digest leaves out. A start probe reads
//! the launch file its lobby would hand the game, the same way the launch
//! reads it (`SpawnRequest::read_preview`), binds the match's Rules as the
//! fresh load binds them (`loading::network_rules`), and reports the start's
//! `build`, `rules` and `asset_files` parts as the lobby reads them from a
//! refused start (`start_hash`), so a room compares what the start does.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;

use crate::app::frontend::spawn_ini::{SpawnGame, SpawnRequest};
use crate::app::process_assets::ProcessAssets;
use crate::app::rules_parts::RulesParts;
use crate::app::shell_network_setup::agreement;
use crate::net::live_commands::{build_part, part_hex, rules_part};

/// The reports' form; a later form gets another number.
pub(crate) const VERSION: u8 = 1;

/// What a launch file's match start would certify (docs/en/spawn.md, "Start
/// probe"). `build`, `rules` and `asset_files` are the start parts of the
/// same names, as a refused start's `start_hash` gives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct StartReport {
    pub v: u8,
    /// The multiplayer version the `build` part digests
    /// (`app::network_build_version`).
    pub version: String,
    pub build: String,
    pub rules: String,
    pub asset_files: String,
    /// The launched mode's rules in parts (docs/en/spawn.md, "Rules parts"),
    /// which say what differs when two games' `rules` do.
    pub rules_parts: RulesParts,
    /// The game-folder files (a loose file's name, else its archive's) whose
    /// pictures or models give this match's simulation other facts than a
    /// retail install's (`RuleSet::file_input_folder_files`), sorted; a mod's
    /// own files are left out, as its rules digest compares them. Empty for
    /// the original game.
    pub art_files: Vec<String>,
    /// The game-folder terrain files this match reads, its map naming a tile
    /// the original game lacks (`ProcessAssets::match_terrain_files`).
    pub terrain_files: Vec<String>,
    /// Whether Ares, Kratos, Phobos and NPatch play in this match as it would
    /// load: what the `rules` part adds to the rules digest.
    pub plays: StartPlays,
}

/// The extensions a match plays (`agreement::start_rules`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct StartPlays {
    pub ares: bool,
    pub kratos: bool,
    pub phobos: bool,
    pub npatch: bool,
    pub npatch_fixes: bool,
}

/// The game-folder art files that change what a match start certifies, in
/// each theater (docs/en/spawn.md, "Art check").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ArtReport {
    pub v: u8,
    pub art_files: Vec<ArtFile>,
}

/// One file of an [`ArtReport`], with the theaters whose matches it changes,
/// in definition order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ArtFile {
    pub file: String,
    pub theaters: Vec<&'static str>,
}

/// The start a network launch of `request` would certify, from `process`, the
/// sources the launch's game would load (`spawn_probe::start_probe`). In the
/// order of a real start: the launch file's checks and its players' rules
/// (`App::start_spawn_session`), its setup and map (`install_external_setup`),
/// the match's Rules as the fresh load binds them, then the agreement and
/// the start parts (`install_gameplay`).
pub(crate) fn start_report(
    config: &crate::util::config::GameConfig,
    process: &mut ProcessAssets,
    request: SpawnRequest,
) -> Result<StartReport> {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    request.check_room_read()?;
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(
        process.manager().context("retail assets are unavailable")?,
    )?;
    let request = request.admit_loaded_modes(&modes)?;
    request.check_country_limits(process.reads_ares_way())?;
    let SpawnGame::Network(network) = request.game else {
        bail!("only a multiplayer launch has a match start to probe");
    };
    let mut launch = network.session;
    // A launcher's room without `[Relay] Room` has no host to share rules:
    // each player plays their own (`App::start_spawn_session`).
    launch.options.host_rules =
        super::spawn_launch::unhosted_network_rules(process.personal_rules());
    process.use_personal_rules(
        launch
            .options
            .host_rules
            .personal_rules()
            .map_err(|error| anyhow!("the room's rules do not read: {error}"))?,
    );
    let path = launch
        .selected_map_file
        .clone()
        .context("the launch has no map")?;
    // A launcher stages the map it generated; a seed is generated at load.
    ensure!(
        !crate::map::rmg::is_seed_selection(&path),
        "a start probe reads a generated map, not its seed file"
    );
    let mut session = MatchSession::default();
    crate::app::shell_network_setup::accept_external_launch(
        Some(config),
        &mut session,
        process,
        launch.clone(),
        NetworkReturnContext::Wol,
        None,
    )?;
    let map = {
        let assets = process.manager().context("retail assets are unavailable")?;
        let loaded =
            crate::map::source::load_network_map_ini(&config.paths.ra2_dir, &path, assets)?;
        crate::map::map_file::MapFile::from_ini(loaded.ini)?
    };
    let rules = crate::app::loading::network_rules::bound_network_rules(process, &launch, &map)?;
    // As `install_gameplay` asks them: the terrain before the agreement.
    let terrain = process.match_terrain_digest().map_err(anyhow::Error::msg)?;
    let version = crate::app::network_build_version();
    let multiplayer = agreement::local(&version, Some(config), &session, process)?;
    let certified = agreement::start_rules(multiplayer.rules_digest, terrain.as_deref(), &rules);
    let rules_parts = process
        .multiplayer_rules_parts(&[launch.mode.override_file.as_str()])
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .next()
        .context("no rules parts for the launched mode")?;
    let mut art_files = agreement::start_picture_files(&rules, process);
    art_files.sort();
    art_files.dedup();
    Ok(StartReport {
        v: VERSION,
        build: part_hex(build_part(&version)),
        rules: part_hex(rules_part(&certified)),
        asset_files: part_hex(rules.file_inputs_hash()),
        version,
        rules_parts,
        art_files,
        terrain_files: process.match_terrain_files().to_vec(),
        plays: StartPlays {
            ares: rules.ares(),
            kratos: rules.kratos(),
            phobos: rules.phobos(),
            npatch: rules.npatch(),
            npatch_fixes: rules.npatch_fixes(),
        },
    })
}

/// The game-folder art files that change what a match start certifies in any
/// theater: the startup Rules of the default Skirmish mode, under the rules a
/// network match plays (`spawn_launch::unhosted_network_rules`), bound in each
/// theater on a map that adds nothing (`loading::network_rules`). A map's own
/// Rules can read more art; a room's start probe names those.
pub(crate) fn art_check(process: &mut ProcessAssets) -> Result<ArtReport> {
    let (mode_file, class) = {
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(
            process.manager().context("retail assets are unavailable")?,
        )?;
        let mode = crate::skirmish_modes::default_skirmish_mode(&modes)
            .context("the selected mode catalog has no Skirmish game mode")?;
        (mode.override_file.clone(), mode.class)
    };
    let network = super::spawn_launch::unhosted_network_rules(process.personal_rules())
        .personal_rules()
        .map_err(|error| anyhow!("the network rules do not read: {error}"))?;
    process.use_personal_rules(network);
    let mut files: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for (theater, _) in crate::rules::theater::theater_names_and_extensions() {
        let rules = crate::app::loading::network_rules::bound_theater_rules(
            process, theater, &mode_file, class,
        )?;
        for file in agreement::start_picture_files(&rules, process) {
            let theaters = files.entry(file).or_default();
            if !theaters.contains(&theater) {
                theaters.push(theater);
            }
        }
    }
    Ok(ArtReport {
        v: VERSION,
        art_files: files
            .into_iter()
            .map(|(file, theaters)| ArtFile { file, theaters })
            .collect(),
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn start_report_serializes_the_documented_shape() {
        let report = StartReport {
            v: VERSION,
            version: "0.4.8:abc".into(),
            build: part_hex(build_part("0.4.8:abc")),
            rules: part_hex(rules_part("digest")),
            asset_files: part_hex(7),
            rules_parts: RulesParts::for_test(),
            art_files: vec!["expandmd97.mix".into()],
            terrain_files: Vec::new(),
            plays: StartPlays {
                ares: false,
                kratos: false,
                phobos: false,
                npatch: false,
                npatch_fixes: false,
            },
        };
        let value = serde_json::to_value(&report).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "art_files",
                "asset_files",
                "build",
                "plays",
                "rules",
                "rules_parts",
                "terrain_files",
                "v",
                "version"
            ]
        );
        assert_eq!(value["v"], 1);
        assert_eq!(value["asset_files"], "0000000000000007");
        for part in ["build", "rules", "asset_files"] {
            let hex = value[part].as_str().unwrap();
            assert_eq!(hex.len(), 16);
            assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }
        assert_eq!(
            value["plays"],
            serde_json::json!({"ares":false,"kratos":false,"phobos":false,
                "npatch":false,"npatch_fixes":false})
        );
    }

    #[test]
    fn art_report_names_each_file_with_its_theaters() {
        let report = ArtReport {
            v: VERSION,
            art_files: vec![ArtFile {
                file: "expandmd97.mix".into(),
                theaters: vec!["TEMPERATE", "SNOW"],
            }],
        };
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::json!({"v":1,"art_files":[{"file":"expandmd97.mix",
                "theaters":["TEMPERATE","SNOW"]}]})
        );
    }
}
