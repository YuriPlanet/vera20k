//! One build/features and resolved selected-mode rules agreement for both
//! multiplayer adapters. ProcessAssets retains the actual source/digest owner.

use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;
use crate::util::config::GameConfig;
use anyhow::{Result, anyhow};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MultiplayerAgreement {
    pub version: String,
    pub rules_digest: String,
}

/// Compute this game's multiplayer rules agreement for `build_version`.
pub fn local(
    build_version: &str,
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &mut ProcessAssets,
) -> Result<MultiplayerAgreement> {
    if !process_assets.sync_room_inis(session.room_ini_inputs())? {
        return Ok(MultiplayerAgreement {
            version: build_version.to_owned(),
            rules_digest: "0".repeat(64),
        });
    }
    let rules = session
        .network_personal_rules()
        .ok_or_else(|| anyhow!("no setup"))?
        .map_err(|error| anyhow!("the host's rules do not read: {error}"))?;
    process_assets.use_personal_rules(rules);
    // VERA: a match that seats no computer reads the original AI INI, as its
    // load does (`LoadingStartup::ai_file`).
    let seats_computers = session.network_seats_computers();
    if session.campaign_room().is_some() {
        let rules_digest = process_assets
            .multiplayer_match_rules_digest("", seats_computers)
            .map_err(anyhow::Error::msg)?;
        return Ok(MultiplayerAgreement {
            version: build_version.to_owned(),
            rules_digest,
        });
    }
    let setup = session.network_setup().ok_or_else(|| anyhow!("no setup"))?;
    let file = setup
        .selected_map_file
        .as_deref()
        .ok_or_else(|| anyhow!("no selected map"))?;
    let mode = setup.mode.override_file.clone();
    let seed_options = if crate::map::rmg::is_seed_selection(file) {
        let root = &game_config
            .ok_or_else(|| anyhow!("no asset directory"))?
            .paths
            .ra2_dir;
        let source_file = session
            .network_local_map_source()
            .and_then(|source| match source {
                crate::map::source::LoadedMapSource::Loose { path, .. } => path.to_str(),
                _ => None,
            })
            .unwrap_or(file);
        let assets = process_assets
            .manager()
            .ok_or_else(|| anyhow!("assets missing"))?;
        let ares = process_assets.reads_ares_way();
        crate::map::source::load_network_map_ini(root, source_file, assets)
            .ok()
            .map(|loaded| {
                let mut options = crate::map::rmg::RmgOptions::default();
                options.apply_sed(&loaded.ini, ares);
                options.normalize();
                options
            })
    } else {
        None
    };
    let digest = if let Some(options) = seed_options.as_ref() {
        process_assets.multiplayer_generated_rules_digest(&mode, options, seats_computers)
    } else {
        process_assets.multiplayer_match_rules_digest(&mode, seats_computers)
    }
    .map_err(anyhow::Error::msg)?;
    let digest = match session.room_inis() {
        Some(pack) => crate::util::sha256::sha256_hex(
            format!("VERA room INIs v1\0{digest}\0{}", pack.source_sha256).as_bytes(),
        ),
        None => digest,
    };
    Ok(MultiplayerAgreement {
        version: build_version.to_owned(),
        rules_digest: digest,
    })
}

/// VERA: log the match's rules in parts (`app::rules_parts`), so a refused
/// start can be read against another player's log.
pub fn log_rules_parts(session: &MatchSession, process_assets: &ProcessAssets) {
    let Some(mode) = session
        .network_setup()
        .map(|setup| setup.mode.override_file.as_str())
    else {
        return;
    };
    match process_assets.multiplayer_rules_parts(&[mode]) {
        Ok(parts) => {
            for parts in parts {
                log::info!("Rules parts: {}", parts.json());
            }
        }
        Err(error) => log::warn!("No rules parts: {error}"),
    }
}

pub use crate::app::mod_files::changed_files_text;

/// VERA: what a refused join or start says when the players' rules differ.
/// Each game knows only its own files, so it names what it changes from the
/// original game ([`own_changes_text`]), or says it plays the original, so
/// the change is in another player's.
pub fn rules_differ_text(mods: &Mods, process_assets: &ProcessAssets) -> String {
    let own = own_changes_text(mods, process_assets)
        .unwrap_or_else(|| crate::i18n::tr("VERA:RulesDifferOriginal"));
    format!("{} {own}", crate::i18n::tr("VERA:RulesDiffer"))
}

/// A published online ruleset replaces these loose gameplay INIs before play.
pub fn online_original_game_changes<'a>(
    mod_title: Option<&'a str>,
    assets: &'a ProcessAssets,
) -> Vec<OriginalGameChange<'a>> {
    let mut changes = original_game_changes(mod_title, assets);
    if assets.official_online_ini_roots_are_stock() {
        changes.retain(|change| !matches!(change, OriginalGameChange::IniRoots));
    }
    changes.retain(|change| !matches!(change,
        OriginalGameChange::ChangedFiles(files) if files.iter().all(|file| assets.official_online_replaces_loose_file(file))
    ));
    changes
}

/// One way this game changes the original game, which other players'
/// games must change the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginalGameChange<'a> {
    /// The mod in use, by its title.
    Mod(&'a str),
    /// RA2 Mode is on (`util::ra2_launch`, docs/en/ra2-mode.md).
    Ra2,
    /// `VERA.INI`'s INI roots that games compare (`IniRoots::agreed_files`)
    /// or its theater suffix are not YR's.
    IniRoots,
    /// The Ares setting where it decides which game this is
    /// (`ProcessAssets::agreed_ares_setting`), never Auto.
    Ares(crate::util::ares_launch::AresSetting),
    /// The rules enable Kratos (forced or detected from ART).
    Kratos,
    /// The startup rules play Phobos (`ProcessAssets::startup_phobos`).
    Phobos,
    /// The game-folder files that change the original game.
    ChangedFiles(&'a [String]),
    /// Yuri's Revenge without its patch 1.001
    /// (`retail_sources::OriginalFiles::unpatched`).
    Unpatched,
    /// The original game's own archives, by name, that hold other rules than
    /// the original game's (`retail_sources::OriginalFiles::edited`).
    EditedOriginalFiles(&'a [String]),
    /// The original game's shipped archives hold altered or missing art/model
    /// files relative to unmodified Yuri's Revenge 1.001
    /// (`rules::retail_art_hash::shipped_art_differs`), detected on a refused
    /// match start.
    EditedOriginalArt,
}

/// What this game changes from the original game: its mod, RA2 Mode or else
/// `VERA.INI`'s INI roots (RA2 Mode picks its own), the Ares setting where it decides which game this is,
/// changed game files, then the original game's own files where they are not
/// the original game's (a missing patch 1.001, edited archives;
/// `ProcessAssets::original_files`), in that order. The rules-differ text
/// names them all, Quick Match refuses on the first. Ares comes before the
/// files: On can mount the installation's `ares.mix`, which counts as a
/// changed file, and a box naming the files would send the player to delete
/// it. Empty when it plays the original.
/// The Options switches never count: the room decides which its players play
/// (`MatchSession::network_personal_rules`). Nor does the Ares setting Off
/// without a mod whose `ares.mix` it leaves out, or On with one: each opens
/// the game Auto opens.
pub fn original_game_changes<'a>(
    mod_title: Option<&'a str>,
    assets: &'a crate::app::process_assets::ProcessAssets,
) -> Vec<OriginalGameChange<'a>> {
    let ares = assets.agreed_ares_setting();
    let files = assets.changed_game_files();
    let original = assets.original_files();
    let ra2 = crate::util::ra2_launch::enabled();
    [
        mod_title.map(OriginalGameChange::Mod),
        ra2.then_some(OriginalGameChange::Ra2),
        (!ra2 && !assets.stock_ini_roots()).then_some(OriginalGameChange::IniRoots),
        (ares != crate::util::ares_launch::AresSetting::Auto)
            .then_some(OriginalGameChange::Ares(ares)),
        assets
            .startup_kratos()
            .then_some(OriginalGameChange::Kratos),
        assets
            .startup_phobos()
            .then_some(OriginalGameChange::Phobos),
        (!files.is_empty()).then_some(OriginalGameChange::ChangedFiles(files)),
        original.unpatched.then_some(OriginalGameChange::Unpatched),
        (!original.edited.is_empty())
            .then_some(OriginalGameChange::EditedOriginalFiles(&original.edited)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// `changes` as the `Vera-Changes` sign-in header names them, so that a room
/// whose rules differ hears which of them only one game has
/// (docs/en/lobby-protocol.md "Sign-in headers"): percent-encoded JSON with
/// `mod`, `ini_roots: true`, `ares: "on"|"off"` and `files` with `count`, each
/// left out when unchanged, `{}` for the original game. `files` names the
/// changed game files, then the original game's edited archives, which the
/// lobby names as it does any changed file. A missing patch 1.001 has no
/// name there: the room line says the installed game files differ
/// (`LobbyNoChangesNamed`), and this game's own text names it. Texts keep to
/// the lobby's 64 bytes of whole characters without control characters, and
/// the files to the lobby's first 32 names.
pub fn changes_header(changes: &[OriginalGameChange]) -> String {
    use crate::util::ares_launch::AresSetting;
    use serde_json::{Map, Value};
    const FILES: usize = 32;
    let text = |text: &str| {
        let mut kept = String::new();
        for c in text.chars().filter(|c| !c.is_control()) {
            if kept.len() + c.len_utf8() > 64 {
                break;
            }
            kept.push(c);
        }
        kept
    };
    let mut header = Map::new();
    let mut files: Vec<&String> = Vec::new();
    for change in changes {
        match *change {
            OriginalGameChange::Mod(name) => {
                header.insert("mod".into(), text(name).into());
            }
            // The lobby names no RA2 Mode, and RA2 Mode does read other
            // INI roots, so lobbies and older games keep naming it so.
            OriginalGameChange::Ra2 | OriginalGameChange::IniRoots => {
                header.insert("ini_roots".into(), true.into());
            }
            OriginalGameChange::Ares(AresSetting::On) => {
                header.insert("ares".into(), "on".into());
            }
            OriginalGameChange::Ares(AresSetting::Off) => {
                header.insert("ares".into(), "off".into());
            }
            OriginalGameChange::Ares(AresSetting::Auto) => {}
            OriginalGameChange::Kratos => {
                header.insert("kratos".into(), true.into());
            }
            OriginalGameChange::Phobos => {
                header.insert("phobos".into(), true.into());
            }
            OriginalGameChange::ChangedFiles(named)
            | OriginalGameChange::EditedOriginalFiles(named) => files.extend(named),
            OriginalGameChange::Unpatched | OriginalGameChange::EditedOriginalArt => {}
        }
    }
    if !files.is_empty() {
        let named: Vec<Value> = files
            .iter()
            .take(FILES)
            .map(|file| text(file).into())
            .collect();
        header.insert("files".into(), named.into());
        header.insert("count".into(), files.len().min(65535).into());
    }
    Value::Object(header)
        .to_string()
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The text naming each of this game's [`original_game_changes`]; `None`
/// when it plays the original.
pub fn own_changes_text(mods: &Mods, process_assets: &ProcessAssets) -> Option<String> {
    changes_text(original_game_changes(mods.title(), process_assets))
}

/// VERA: the rules a match's start certifies (`StartupAgreement::new`): the
/// room's digest, then what only the loaded match says. `terrain` names the
/// game folder's terrain files a match read whose map needs them
/// (`ProcessAssets::match_terrain_digest`). `rules` are the loaded match's,
/// for whether Ares, Kratos or Phobos plays in it: with the same files these
/// can differ only between a player whose setting is Off and one it is not,
/// and only when the match's mode or map holds one of their keys, which the
/// room's digest cannot know (`ProcessAssets::agreed_ares_setting`). All add
/// nothing to a match of the original game on its own terrain.
pub fn start_rules(
    mut rules_digest: String,
    terrain: Option<&str>,
    rules: &crate::rules::ruleset::RuleSet,
) -> String {
    if let Some(terrain) = terrain {
        rules_digest.push_str(" terrain ");
        rules_digest.push_str(terrain);
    }
    if rules.ares() {
        rules_digest.push_str(" ares");
    }
    // Kratos' switch follows the same data and the player's setting, so two
    // peers whose games differ by it must not start together.
    if rules.kratos() {
        rules_digest.push_str(" kratos");
    }
    // Phobos' launch setting and the map's keys can turn it on where the
    // room's startup digest saw neither; the loaded rules name that answer.
    if rules.phobos() {
        rules_digest.push_str(" phobos");
    }
    // NPatch's launch setting and the map's keys can turn it on where the
    // room's startup digest saw neither; the loaded rules name both answers.
    if rules.npatch() {
        rules_digest.push_str(" npatch");
    }
    if rules.npatch_fixes() {
        rules_digest.push_str(" npatch fixes");
    }
    rules_digest
}

/// VERA: whether the Ares setting Off is what keeps Ares from playing in the
/// loaded match (`RuleSet::ares_kept_off`): its rules or map hold an Ares key.
/// No room compares that and the rules parts leave it out; the match's start
/// does ([`start_rules`]).
pub fn match_keeps_ares_off(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.resources.rules.ares_kept_off())
}

/// VERA: the game-folder files that change what the loaded match's
/// simulation reads from pictures and models
/// (`RuleSet::file_input_folder_files`), which its start certifies and no
/// room compares. A selected mod's own files are left out: the rules digest
/// compares them with the mod.
pub fn match_picture_files(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
) -> Vec<String> {
    let Some(runtime) = sim_runtime.runtime() else {
        return Vec::new();
    };
    start_picture_files(&runtime.resources.rules, process_assets)
}

/// The theater name recorded on the loaded match session, if one is active.
pub fn match_theater(sim_runtime: &SimHost) -> Option<&str> {
    sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.session().theater())
}

/// [`match_picture_files`] of `rules`, the Rules a match binds: those the
/// loaded match certifies, or the ones a launcher's start probe binds
/// without loading it (`app::start_probe`).
pub fn start_picture_files(
    rules: &crate::rules::ruleset::RuleSet,
    process_assets: &ProcessAssets,
) -> Vec<String> {
    let mut files = rules.file_input_folder_files();
    if let Some(assets) = process_assets.manager() {
        files.retain(|file| !assets.from_mod_folder(file));
    }
    files
}

/// The files a refused start names: first what only this match read of the
/// game folder (`read`), which no room compared and the box's three names
/// should not push out, then the changed game files, each file once. `None`
/// when the match read none besides the changed files, named already.
fn start_files(changed: &[String], read: impl IntoIterator<Item = String>) -> Option<Vec<String>> {
    let mut files = Vec::new();
    for file in read {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    if files.iter().all(|file| changed.contains(file)) {
        return None;
    }
    for file in changed {
        if !files.contains(file) {
            files.push(file.clone());
        }
    }
    Some(files)
}

/// VERA: [`own_changes_text`] for a start the players' games refused. A match
/// whose map names a tile the original game lacks also read this game's
/// terrain files (`ProcessAssets::match_terrain_files`), and a game folder
/// can change what a match's simulation reads from pictures and models
/// ([`match_picture_files`]). No room compares either, so they are named
/// before the changed files. And where the Ares setting Off is what keeps
/// Ares from playing in the match (`RuleSet::ares_kept_off`), which no room
/// compares either, it is named as the setting. Kratos and Phobos loaded by
/// the mode or map are named where the startup rules did not already name
/// them.
pub fn start_changes_text(
    mods: &Mods,
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
) -> Option<String> {
    let assets = process_assets;
    let mut changes = original_game_changes(mods.title(), assets);
    if match_keeps_ares_off(sim_runtime)
        && !changes
            .iter()
            .any(|change| matches!(change, OriginalGameChange::Ares(_)))
    {
        let before_files = changes
            .iter()
            .position(|change| matches!(change, OriginalGameChange::ChangedFiles(_)))
            .unwrap_or(changes.len());
        changes.insert(
            before_files,
            OriginalGameChange::Ares(crate::util::ares_launch::AresSetting::Off),
        );
    }
    if !assets.startup_kratos()
        && sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.resources.rules.kratos())
    {
        changes.push(OriginalGameChange::Kratos);
    }
    if !assets.startup_phobos()
        && sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.resources.rules.phobos())
    {
        changes.push(OriginalGameChange::Phobos);
    }
    let read = assets
        .match_terrain_files()
        .iter()
        .cloned()
        .chain(match_picture_files(sim_runtime, process_assets));
    let files = start_files(assets.changed_game_files(), read);
    if let Some(files) = &files {
        changes.retain(|change| !matches!(change, OriginalGameChange::ChangedFiles(_)));
        changes.push(OriginalGameChange::ChangedFiles(files));
    }
    if assets.shipped_art_differs(match_theater(sim_runtime)) {
        changes.push(OriginalGameChange::EditedOriginalArt);
    }
    changes_text(changes)
}

/// The changes, then what the player can do about the original game's own
/// files: neither is a file to move out of the game folder.
fn changes_text(changes: Vec<OriginalGameChange<'_>>) -> Option<String> {
    use crate::i18n::{tr, tr_fill};
    let mut fixes: Vec<String> = Vec::new();
    for change in &changes {
        let fix = match change {
            OriginalGameChange::Unpatched => Some(tr("VERA:RulesFixUnpatched")),
            OriginalGameChange::EditedOriginalFiles(_) | OriginalGameChange::EditedOriginalArt => {
                Some(tr("VERA:RulesFixEditedFiles"))
            }
            _ => None,
        };
        if let Some(fix) = fix
            && !fixes.contains(&fix)
        {
            fixes.push(fix);
        }
    }
    let named: Vec<String> = changes
        .into_iter()
        .map(|change| match change {
            OriginalGameChange::Mod(name) => tr_fill("VERA:RulesChangeMod", &[("name", &name)]),
            OriginalGameChange::Ra2 => tr("VERA:RulesChangeRa2"),
            OriginalGameChange::IniRoots => tr("VERA:RulesChangeIniRoots"),
            OriginalGameChange::Ares(setting) => tr_fill(
                "VERA:RulesChangeAres",
                &[(
                    "setting",
                    &crate::ui::main_menu_dialogs::options::ares_label(setting),
                )],
            ),
            OriginalGameChange::Kratos => tr("VERA:RulesChangeKratos"),
            OriginalGameChange::Phobos => tr("VERA:RulesChangePhobos"),
            OriginalGameChange::ChangedFiles(files) => changed_files_text(files),
            OriginalGameChange::Unpatched => tr("VERA:RulesChangeUnpatched"),
            OriginalGameChange::EditedOriginalFiles(files) => tr_fill(
                "VERA:RulesChangeEditedFiles",
                &[("files", &changed_files_text(files))],
            ),
            OriginalGameChange::EditedOriginalArt => tr("VERA:RulesChangeEditedArt"),
        })
        .collect();
    (!named.is_empty()).then(|| {
        let mut text = tr_fill("VERA:RulesDifferChanges", &[("changes", &named.join(", "))]);
        for fix in fixes {
            text.push(' ');
            text.push_str(&fix);
        }
        text
    })
}

/// VERA: what the lobby tells a player on arrival whose own original game
/// files keep them out of the original game's rooms
/// (`ProcessAssets::original_files`): every other change is one the player
/// made and knows, but these come with the installation. `None` for a game
/// that has none of them.
pub fn original_files_notice(process_assets: &ProcessAssets) -> Option<String> {
    use crate::i18n::{tr, tr_fill};
    let original = process_assets.original_files();
    let mut text = Vec::new();
    if original.unpatched {
        text.push(tr("VERA:LobbyUnpatchedNotice"));
    }
    if !original.edited.is_empty() {
        text.push(tr_fill(
            "VERA:LobbyEditedFilesNotice",
            &[("files", &changed_files_text(&original.edited))],
        ));
    }
    (!text.is_empty()).then(|| text.join(" "))
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::util::ares_launch::AresSetting;
    use serde_json::{Value, json};

    /// Phobos' loaded answer is named by the start like Ares', Kratos' and
    /// NPatch's, because a mode or map can turn it on after the room's digest.
    #[test]
    fn a_start_names_phobos_loaded_by_the_match() {
        use crate::rules::ini_parser::IniFile;
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[General]\nPhobos=yes\n"),
            &IniFile::empty(),
        )
        .unwrap();
        assert!(rules.phobos());
        assert_eq!(
            start_rules("digest".to_owned(), None, &rules),
            "digest phobos"
        );
        let stock = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::empty(),
            &IniFile::empty(),
        )
        .unwrap();
        assert_eq!(start_rules("digest".to_owned(), None, &stock), "digest");
    }

    /// A start certifies the room's digest alone for a match of the original
    /// game on its own terrain. On a map with an Ares key, the player whose
    /// Ares setting is Off and the one set to Auto loaded other rules from
    /// the same files, and their starts differ; on a map without one they
    /// loaded the same and their starts agree. The terrain files a match read
    /// are named too.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_start_names_what_only_the_loaded_match_says() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::process_owner::NativeScenarioRulesPrefix;
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let loaded = |ares_off: bool, map: &str| {
            crate::rules::retail_ini_fixture::retail_rules_owner(&assets)
                .with_ares_mix(false)
                .with_ares_keys_off(ares_off)
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::from_str(map),
                )
                .unwrap()
                .into_parts()
                .0
        };
        let start = |ares_off, map| start_rules("digest".to_owned(), None, &loaded(ares_off, map));
        assert_eq!(start(true, ""), "digest");
        assert_eq!(start(false, ""), "digest");
        let ares_key = "[HTNK]\nImmuneToAbduction=yes\n";
        assert_eq!(start(true, ares_key), "digest");
        assert_ne!(start(false, ares_key), "digest");
        let terrain = start_rules("digest".to_owned(), Some("files"), &loaded(true, ""));
        assert_ne!(terrain, "digest");
    }

    /// A refused start names the terrain and picture files its match read
    /// before the changed game files, each file once, and adds nothing when
    /// the match read no others.
    #[test]
    fn a_refused_start_names_what_its_match_read_first_and_once() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<_>>()
        };
        let changed = names(&["rulesmd.ini", "expandmd07.mix"]);
        assert_eq!(start_files(&changed, names(&[])), None);
        assert_eq!(start_files(&changed, names(&["expandmd07.mix"])), None);
        assert_eq!(
            start_files(
                &changed,
                names(&["clear01.sno", "expandmd07.mix", "gtpowrmk.shp"])
            ),
            Some(names(&[
                "clear01.sno",
                "expandmd07.mix",
                "gtpowrmk.shp",
                "rulesmd.ini"
            ]))
        );
        assert_eq!(
            start_files(&[], names(&["gtpowrmk.shp", "gtpowrmk.shp"])),
            Some(names(&["gtpowrmk.shp"]))
        );
    }

    /// The `Vera-Changes` header names each change in the JSON and bounds the
    /// lobby takes: Auto is no change, texts keep to 64 bytes of whole
    /// characters without control characters, and the files to the first 32
    /// of their count, all in the characters a header may carry. The original
    /// game's edited archives follow the changed files; a missing patch 1.001
    /// has no name there.
    #[test]
    fn the_changes_header_names_what_the_lobby_compares() {
        let decoded = |header: String| -> Value {
            assert!(
                header
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"%-_.~".contains(&byte)),
                "{header}"
            );
            let mut bytes = Vec::new();
            let mut rest = header.as_str();
            while let Some((before, after)) = rest.split_once('%') {
                bytes.extend_from_slice(before.as_bytes());
                bytes.push(u8::from_str_radix(&after[..2], 16).unwrap());
                rest = &after[2..];
            }
            bytes.extend_from_slice(rest.as_bytes());
            serde_json::from_slice(&bytes).unwrap()
        };
        assert_eq!(decoded(changes_header(&[])), json!({}));
        assert_eq!(
            decoded(changes_header(&[OriginalGameChange::Ares(
                AresSetting::Auto
            )])),
            json!({})
        );
        assert_eq!(
            decoded(changes_header(&[OriginalGameChange::Phobos])),
            json!({"phobos": true})
        );
        let title = format!("Long\u{7}ModName {}", "é".repeat(40));
        let files: Vec<String> = (0..40).map(|n| format!("expandmd{n:02}.mix")).collect();
        let header = changes_header(&[
            OriginalGameChange::Mod(&title),
            OriginalGameChange::IniRoots,
            OriginalGameChange::Ares(AresSetting::Off),
            OriginalGameChange::ChangedFiles(&files),
        ]);
        assert_eq!(
            decoded(header),
            json!({
                "mod": format!("LongModName {}", "é".repeat(26)),
                "ini_roots": true,
                "ares": "off",
                "files": files[..32],
                "count": 40,
            })
        );
        let changed = ["rulesmd.ini".to_owned()];
        let archives = ["expandmd01.mix".to_owned()];
        assert_eq!(
            decoded(changes_header(&[
                OriginalGameChange::ChangedFiles(&changed),
                OriginalGameChange::Unpatched,
                OriginalGameChange::EditedOriginalFiles(&archives),
            ])),
            json!({"files": ["rulesmd.ini", "expandmd01.mix"], "count": 2})
        );
        assert_eq!(
            decoded(changes_header(&[OriginalGameChange::Unpatched])),
            json!({})
        );
        assert_eq!(
            decoded(changes_header(&[OriginalGameChange::EditedOriginalArt])),
            json!({})
        );
    }

    /// When a refused start finds altered or missing shipped art archives,
    /// `start_changes_text` names that difference and pairs it with the
    /// repair/reinstall guidance instead of falling back to "original rules".
    #[test]
    fn refused_start_names_edited_original_art_archives() {
        let mods = Mods::default();
        let sim_runtime = SimHost::without_drivers_for_test();
        let mut process_assets = ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        assert_eq!(
            start_changes_text(&mods, &sim_runtime, &process_assets),
            None
        );
        process_assets.set_shipped_art_differs_for_test(Some(true));
        let text = start_changes_text(&mods, &sim_runtime, &process_assets)
            .expect("edited original art should produce mismatch text");
        assert!(
            text.contains(&crate::i18n::tr("VERA:RulesChangeEditedArt")),
            "{text}"
        );
        assert!(
            text.contains(&crate::i18n::tr("VERA:RulesFixEditedFiles")),
            "{text}"
        );
        // Deduplicate repair guidance when both rules and art archive changes are formatted,
        // and preserve EditedOriginalArt alongside ChangedFiles (e.g. a cosmetic pack on top
        // of stripped original archives).
        let archives = ["ra2md.mix".to_owned()];
        let combined = changes_text(vec![
            OriginalGameChange::EditedOriginalFiles(&archives),
            OriginalGameChange::EditedOriginalArt,
        ])
        .expect("combined changes text");
        let fix = crate::i18n::tr("VERA:RulesFixEditedFiles");
        assert_eq!(combined.matches(&fix).count(), 1, "{combined}");

        let pack = ["expandmd98.mix".to_owned()];
        let with_pack = changes_text(vec![
            OriginalGameChange::ChangedFiles(&pack),
            OriginalGameChange::EditedOriginalArt,
        ])
        .expect("pack plus edited art text");
        assert!(with_pack.contains("expandmd98.mix"), "{with_pack}");
        assert!(
            with_pack.contains(&crate::i18n::tr("VERA:RulesChangeEditedArt")),
            "{with_pack}"
        );
        assert!(with_pack.contains(&fix), "{with_pack}");
    }
}
