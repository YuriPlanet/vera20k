//! Neutral top-level launch dispatch for interactive and capture modes.
//!
//! Capture vectors reach their sealed parsers unchanged. Interactive arguments
//! pass through the retail switch table before shell dispatch. This module
//! owns only mode routing and the strict tactical profile/contract/output
//! boundary.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

use crate::app::diagnostics::shell_capture::{
    self, AppLaunchMode as ShellAppLaunchMode, ShellCaptureRequest,
};
use crate::app::diagnostics::tactical_capture::request::TACTICAL_CAPTURE_FLAG;
pub use crate::app::diagnostics::tactical_capture::request::{
    TacticalCaptureCheckpoint, TacticalCaptureRequest,
};
use crate::app::frontend::startup_options::{
    RetailStartupOptions, StartupExit, consume_retail_switches,
};
use crate::sim::headless_scenario::recording::RecordedMatch;
use crate::sim::replay::yrrp;
#[cfg(feature = "video")]
use crate::app::diagnostics::replay_video::REPLAY_VIDEO_FLAG;
#[cfg(feature = "video")]
pub use crate::app::diagnostics::replay_video::ReplayVideoRequest;

/// Standalone replay verification and conversion run before window, audio,
/// profile or online service startup. Retail bytes are opened read-only by the
/// existing loader.
pub fn try_replay_verify<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let convert = match args.next()?.to_str()? {
        "--replay-verify" => false,
        "--replay-convert" => true,
        _ => return None,
    };
    Some((|| {
        let usage = if convert {
            "usage: vera20k --replay-convert <recording> <new.vrep> --ra2-dir <retail-directory>"
        } else {
            "usage: vera20k --replay-verify <recording> --ra2-dir <retail-directory> \
             [--client-dir <cncnet-directory>]"
        };
        let path = PathBuf::from(args.next().context(usage)?);
        let output = if convert {
            Some(PathBuf::from(args.next().context(usage)?))
        } else {
            None
        };
        ensure!(
            args.next().as_deref() == Some(OsStr::new("--ra2-dir")),
            usage
        );
        let retail_dir = PathBuf::from(args.next().context(usage)?);
        if yrrp::is_recording(&path) && !convert {
            let client_dir = match args.next() {
                Some(name) if name == "--client-dir" => {
                    Some(PathBuf::from(args.next().context(usage)?))
                }
                Some(_) => bail!(usage),
                None => None,
            };
            ensure!(args.next().is_none(), usage);
            return verify_cncnet_recording(&path, &retail_dir, client_dir.as_deref());
        }
        ensure!(args.next().is_none(), usage);
        if let Some(output) = &output {
            ensure!(output.extension() == Some(OsStr::new("vrep")), usage);
            ensure!(!output.exists(), "{} already exists", output.display());
        }
        // These modes precede desktop initialization. The player's profile
        // supplies the bots a recording names, as in the game itself: the one
        // `--settings-dir` selects, else the usual one. Never the replay's
        // own directory.
        let profile = match crate::util::config::requested_settings_dir() {
            Some(profile) => Some(profile.to_owned()),
            None => crate::util::config::default_settings_dir().ok(),
        };
        if let Some(profile) = profile {
            crate::bot_files::set_bots_dir(Some(profile.join("Bots")));
        }
        let replay = crate::sim::replay::ReplayLog::load(&path)?;
        let map = replay_map_file(&path, &replay)?;
        let receipt = match &output {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Some(output) => {
                crate::headless_scenario::pack_replay(&retail_dir, replay, map.as_deref(), output)?
            }
            _ => crate::headless_scenario::verify_replay(&retail_dir, &replay, map.as_deref())?,
        };
        println!("{}", serde_json::to_string(&receipt)?);
        Ok(0)
    })())
}

/// Plays a CnCNet client's recording to its end and prints what it did. Exits
/// 0 when every frame has the recorded checksum, 1 otherwise.
fn verify_cncnet_recording(
    path: &Path,
    retail_dir: &Path,
    client_dir: Option<&Path>,
) -> Result<i32> {
    let recorded = RecordedMatch::open(path, retail_dir, client_dir)?;
    // The recording's own settings choose the edition, not this launch's.
    crate::util::ra2_launch::set_client_match(recorded.recording().settings.ra2_mode);
    let run = crate::headless_scenario::play_recording(&recorded)?;
    println!("{}", serde_json::to_string(&run)?);
    if !run.complete {
        eprintln!("The recording was cut off. It was played up to its last whole frame.");
    }
    Ok(recording_exit_code(&run))
}

fn recording_exit_code(run: &crate::sim::headless_scenario::recording::RecordingRun) -> i32 {
    if let Some(difference) = run.first_difference {
        eprintln!(
            "This match did not stay the recorded one: its checksum differs from frame {} on.",
            difference.frame
        );
    }
    if run.checksums != run.frames {
        eprintln!(
            "The recording has a checksum for only {} of its {} frames, \
             so nothing shows whether the others are the same.",
            run.checksums, run.frames
        );
    }
    if !run.orders_fit() {
        // Not a fault by itself: a unit can die or change hands between the
        // click and the frame of its order, in the recorded match too.
        eprintln!(
            "Of {} orders that name an object, {} name one this match does not have \
             and {} one of another player.",
            run.object_orders, run.unknown_objects, run.foreign_objects
        );
    }
    i32::from(!run.checksums_agree())
}

/// The installer runs this before normal application startup. Keep its argument
/// boundary here with the other launch modes: game-folder values must bypass
/// native substring switches, and Unicode paths must remain OS strings.
pub fn try_game_data_check<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--check-game-data")) {
        return None;
    }
    Some((|| {
        let game_dir = PathBuf::from(
            args.next()
                .context("missing game folder after --check-game-data")?,
        );
        let output_dir = PathBuf::from(args.next().context("missing game-data report directory")?);
        ensure!(
            args.next().is_none(),
            "--check-game-data takes a game folder and report directory"
        );
        crate::app::game_data_check::check_and_write_report(&game_dir, &output_dir)
    })())
}

/// `vera20k --check-language <vera20k.<tag>.ini>`: print what a language file
/// leaves untranslated or gets wrong ([`crate::i18n::check`]). Exits 0 when it
/// is complete, 1 otherwise.
pub fn try_language_check<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--check-language")) {
        return None;
    }
    Some((|| {
        let path = PathBuf::from(
            args.next()
                .context("usage: vera20k --check-language <vera20k.<tag>.ini>")?,
        );
        ensure!(args.next().is_none(), "--check-language takes one file");
        let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let text = String::from_utf8(bytes)
            .with_context(|| format!("{} is not UTF-8 text", path.display()))?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let report = crate::i18n::check(&name, &text);
        print!("{report}");
        Ok(if report.complete() { 0 } else { 1 })
    })())
}

/// `vera20k --version` (docs/en/spawn.md, "Version"): print the build's version
/// as one JSON line and exit, without a game folder. Headless, like `--probe`.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn try_version<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    version_json(args).map(print_line)
}

/// Print one headless command's JSON line, the desktop binary's whole output.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn print_line(line: Result<String>) -> Result<i32> {
    println!("{}", line?);
    Ok(0)
}

/// The JSON line of `--version`, or `None` when `args` is not that command.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn version_json<I>(args: I) -> Option<Result<String>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--version")) {
        return None;
    }
    Some((|| {
        ensure!(args.next().is_none(), "usage: vera20k --version");
        version_line()
    })())
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn version_line() -> Result<String> {
    let report = crate::app::spawn_probe::version_report();
    Ok(serde_json::to_string(&report)?)
}

/// The headless commands a launcher runs (`--version`, `--probe ...`,
/// `--generate-map ...`) with the arguments after the program name: the JSON
/// line the desktop binary prints on stdout, or the error it prints on stderr.
/// `None` when `args` is none of those commands. It never prints or exits, so a
/// host that cannot run a command line (the Android launcher shell, through
/// JNI) calls the same code the desktop `main` does.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn headless_command(args: Vec<OsString>) -> Option<Result<String>> {
    version_json(args.clone())
        .or_else(|| probe_json(args.clone()))
        .or_else(|| generate_map_json(args))
}

/// `vera20k --probe [--ra2-dir <dir>] [--map <path>]` (docs/en/spawn.md): print
/// one JSON object describing what a spawn launch on this installation is
/// checked against, then exit. Headless: no logger, window or audio. `--mod
/// <folder>` and `--no-mod` choose the mod as they do for that launch, `--ares
/// <Auto|On|Off>` the Ares setting spawn.ini's `[Settings] Ares=` will,
/// `--phobos <Auto|On|Off>` the Phobos setting `[Settings] Phobos=` will, and
/// `--lang <tag>` the interface language for probed names and briefings.
/// `vera20k --probe --version` prints what `--version` does: a launcher asks
/// that way because a build from before `--version` refuses the probe
/// argument instead of starting the game.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn try_probe<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    probe_json(args).map(print_line)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn probe_json<I>(args: I) -> Option<Result<String>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--probe")) {
        return None;
    }
    let args: Vec<OsString> = args.collect();
    if args.iter().any(|arg| arg == OsStr::new("--version")) {
        return Some((|| {
            ensure!(args.len() == 1, "usage: vera20k --probe --version");
            version_line()
        })());
    }
    Some((|| {
        let (mod_switch, mut args) = crate::app::mods::take_switch(args)?;
        // Older engines reject unknown probe switches without launching the GUI.
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if args.first().is_some_and(|flag| flag == "--options") {
            args.remove(0);
            let stdin = args.first().is_some_and(|flag| flag == "--stdin");
            if stdin {
                args.remove(0);
            }
            let options = parse_probe_args(args.into_iter())?;
            ensure!(
                options.room.is_none() && options.map.is_none(),
                "options cannot target a room or map"
            );
            ensure!(
                options.start.is_none() && !options.art_check,
                "options cannot go with a start probe or an art check"
            );
            return super::desktop_options::run(
                options.ra2_dir.as_deref(),
                mod_switch.as_ref(),
                options.lang.as_deref(),
                stdin,
            );
        }
        let ares = take_probe_setting(
            &mut args,
            "--ares",
            crate::util::ares_launch::AresSetting::parse,
        )?;
        let phobos = take_probe_setting(
            &mut args,
            "--phobos",
            crate::util::phobos_launch::PhobosSetting::parse,
        )?;
        let probe = parse_probe_args(args.into_iter())?;
        // docs/en/spawn.md "Start probe" and "Art check".
        if let Some(spawn) = probe.start.as_deref() {
            let report = crate::app::spawn_probe::run_desktop_start(
                probe.ra2_dir.as_deref(),
                spawn,
                mod_switch.as_ref(),
                ares,
                phobos,
            )?;
            return Ok(serde_json::to_string(&report)?);
        }
        if probe.art_check {
            let report = crate::app::spawn_probe::run_desktop_art_check(
                probe.ra2_dir.as_deref(),
                mod_switch.as_ref(),
                ares,
                phobos,
            )?;
            return Ok(serde_json::to_string(&report)?);
        }
        let service_url = probe
            .service_url
            .as_deref()
            .map(|url| url.to_str().context("\"--service-url\" is not UTF-8"))
            .transpose()?;
        let report = crate::app::spawn_probe::run_desktop(
            probe.ra2_dir.as_deref(),
            probe.map.as_deref(),
            mod_switch.as_ref(),
            ares,
            phobos,
            probe.room.as_deref(),
            service_url,
            probe.lang.as_deref(),
        )?;
        Ok(serde_json::to_string(&report)?)
    })())
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn take_probe_setting<T>(
    args: &mut Vec<OsString>,
    flag: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>> {
    match args.iter().position(|arg| arg == OsStr::new(flag)) {
        Some(at) => {
            let setting = args
                .get(at + 1)
                .and_then(|value| value.to_str())
                .and_then(parse)
                .with_context(|| format!("{flag:?} needs Auto, On or Off"))?;
            args.drain(at..=at + 1);
            Ok(Some(setting))
        }
        None => Ok(None),
    }
}

/// `--probe`'s paths and options: the game folder, the map, an optional
/// interface language tag, and an online room with the lobby to fetch its
/// official rules from (docs/en/spawn.md "Online rooms"); or a launch file
/// whose match start to report (`--start`, "Start probe"), or an art check
/// (`--art-check`, "Art check").
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Default, PartialEq)]
struct ProbeArgs {
    ra2_dir: Option<PathBuf>,
    map: Option<PathBuf>,
    room: Option<PathBuf>,
    service_url: Option<PathBuf>,
    lang: Option<String>,
    start: Option<PathBuf>,
    art_check: bool,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn parse_probe_args(args: impl Iterator<Item = OsString>) -> Result<ProbeArgs> {
    const USAGE: &str = "usage: vera20k --probe [--ra2-dir <retail-directory>] ([--map <map-file>] [--lang <tag>] [--room <room-file> [--service-url <lobby>]] | --start <spawn.ini> | --art-check)";
    let mut args = args;
    let mut probe = ProbeArgs::default();
    while let Some(flag) = args.next() {
        if flag == OsStr::new("--art-check") {
            ensure!(!probe.art_check, "{flag:?} given twice; {USAGE}");
            probe.art_check = true;
            continue;
        }
        if flag == OsStr::new("--lang") {
            ensure!(probe.lang.is_none(), "{flag:?} given twice; {USAGE}");
            let value = args
                .next()
                .with_context(|| format!("{flag:?} needs a value; {USAGE}"))?;
            let tag = value
                .to_str()
                .with_context(|| format!("\"--lang\" is not UTF-8; {USAGE}"))?
                .trim();
            ensure!(
                !tag.is_empty()
                    && !tag.starts_with('-')
                    && !tag
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control()),
                "\"--lang\" needs a language tag; {USAGE}"
            );
            probe.lang = Some(tag.to_owned());
            continue;
        }
        let slot = if flag == OsStr::new("--ra2-dir") {
            &mut probe.ra2_dir
        } else if flag == OsStr::new("--map") {
            &mut probe.map
        } else if flag == OsStr::new("--room") {
            &mut probe.room
        } else if flag == OsStr::new("--service-url") {
            &mut probe.service_url
        } else if flag == OsStr::new("--start") {
            &mut probe.start
        } else {
            bail!("unexpected probe argument {flag:?}; {USAGE}");
        };
        ensure!(slot.is_none(), "{flag:?} given twice; {USAGE}");
        let value = args
            .next()
            .with_context(|| format!("{flag:?} needs a value; {USAGE}"))?;
        *slot = Some(PathBuf::from(value));
    }
    ensure!(
        probe.service_url.is_none() || probe.room.is_some(),
        "\"--service-url\" fetches a room's rules: give \"--room\" too; {USAGE}"
    );
    // A start probe reads its map and rules from the launch file; an art
    // check reads every theater's, with neither.
    ensure!(
        !(probe.start.is_some() && probe.art_check),
        "\"--start\" and \"--art-check\" are two probes; {USAGE}"
    );
    ensure!(
        (probe.start.is_none() && !probe.art_check)
            || (probe.map.is_none() && probe.room.is_none() && probe.lang.is_none()),
        "\"--start\" and \"--art-check\" take no \"--map\", \"--room\" or \"--lang\"; {USAGE}"
    );
    Ok(probe)
}

/// `vera20k --generate-map (--code <VR1-…> | --sed <file>) --output <path>`
/// (docs/en/spawn.md, "Random maps"): write the random map a share code or
/// `.SED` file describes to `output` and print one JSON line reporting it.
/// Headless, like `--probe`; `--mod <folder>` and `--no-mod` choose the mod.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn try_generate_map<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    generate_map_json(args).map(print_line)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn generate_map_json<I>(args: I) -> Option<Result<String>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--generate-map")) {
        return None;
    }
    Some((|| {
        let (mod_switch, args) = crate::app::mods::take_switch(args.collect())?;
        let (input, output) = parse_generate_map_args(args.into_iter())?;
        let input = match input {
            GenerateMapInput::Code(code) => code,
            GenerateMapInput::Sed(path) => {
                let bytes =
                    std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
                String::from_utf8(bytes)
                    .with_context(|| format!("{} is not UTF-8 text", path.display()))?
            }
        };
        let report =
            crate::app::random_map_file::run_desktop(&input, &output, mod_switch.as_ref())?;
        Ok(serde_json::to_string(&report)?)
    })())
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, PartialEq, Eq)]
enum GenerateMapInput {
    Code(String),
    Sed(PathBuf),
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn parse_generate_map_args(
    args: impl Iterator<Item = OsString>,
) -> Result<(GenerateMapInput, PathBuf)> {
    const USAGE: &str = "usage: vera20k --generate-map (--code <VR1-…> | --sed <file>) \
                         --output <map-file> [--no-mod]";
    let mut args = args;
    let (mut input, mut output) = (None, None);
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag:?} needs a value; {USAGE}"))?;
        let given = if flag == OsStr::new("--code") {
            let code = value
                .into_string()
                .map_err(|_| anyhow::anyhow!("the share code is not Unicode text; {USAGE}"))?;
            input.replace(GenerateMapInput::Code(code)).is_some()
        } else if flag == OsStr::new("--sed") {
            input
                .replace(GenerateMapInput::Sed(PathBuf::from(value)))
                .is_some()
        } else if flag == OsStr::new("--output") {
            output.replace(PathBuf::from(value)).is_some()
        } else {
            bail!("unexpected argument {flag:?}; {USAGE}");
        };
        ensure!(!given, "give one --code or --sed and one --output; {USAGE}");
    }
    Ok((
        input.with_context(|| format!("give --code or --sed; {USAGE}"))?,
        output.with_context(|| format!("give --output; {USAGE}"))?,
    ))
}

#[derive(Debug)]
pub enum AppLaunchMode {
    /// Ordinary launch, carrying whatever the retail switch table decided.
    Interactive(RetailStartupOptions),
    /// External `-SPAWN` launch contract; configuration is read before creating a window.
    Spawn(RetailStartupOptions),
    /// Watch a strictly reconstructed recording through the normal renderer.
    Replay(ReplayLaunchRequest),
    /// Render one recorded match into a video in a hidden window.
    #[cfg(feature = "video")]
    ReplayVideo(ReplayVideoRequest),
    /// A help switch or an invalid `-X` tail: print its text and terminate
    /// before any window is created, exactly as native's switch parser makes
    /// `WinMain` bail.
    Exit(StartupExit),
    ShellCapture(ShellCaptureRequest),
    TacticalCapture(TacticalCaptureRequest),
    /// A hidden run that draws one map's picture for the setup screens.
    MapPicture(crate::app::map_picture::MapPictureRequest),
}

#[derive(Debug)]
pub struct ReplayLaunchRequest {
    pub(crate) watched: WatchedFile,
    pub(crate) retail_dir: PathBuf,
    /// A hidden replay-video launch reuses this request for its retail folder;
    /// its own session owns the encoder and the frame loop.
    #[cfg(feature = "video")]
    pub(crate) video: Option<ReplayVideoRequest>,
}

/// What a `--replay` launch plays.
#[derive(Debug)]
pub(crate) enum WatchedFile {
    Replay {
        replay: Arc<crate::sim::replay::ReplayLog>,
        capture_output: Option<PathBuf>,
        replay_sha256: String,
        /// The recorded map beside the replay file or one folder up: a -SPAWN
        /// game's map exists in no game folder. A file with other bytes is
        /// ignored.
        map_beside: Option<String>,
    },
    /// A CnCNet client's recording.
    Recording {
        recorded: Arc<RecordedMatch>,
        /// The Replays page of an ordinary launch started this copy, and
        /// leaving the match starts that launch again (`app::restart`).
        from_list: bool,
    },
}

impl ReplayLaunchRequest {
    /// The CnCNet client's recording this launch plays, if it is one.
    pub(crate) fn recorded(&self) -> Option<&Arc<RecordedMatch>> {
        match &self.watched {
            WatchedFile::Recording { recorded, .. } => Some(recorded),
            WatchedFile::Replay { .. } => None,
        }
    }

    /// Whether the Replays page of another launch started this one.
    pub(crate) fn from_list(&self) -> bool {
        matches!(
            self.watched,
            WatchedFile::Recording {
                from_list: true,
                ..
            }
        )
    }
}

/// The map file to load instead of the installed one: the map a packed
/// recording carries, else [`map_beside_replay`].
pub(crate) fn replay_map_file(
    path: &Path,
    replay: &crate::sim::replay::ReplayLog,
) -> Result<Option<String>> {
    let startup = replay.standalone_startup()?;
    if let Some(map) = replay.embedded_map() {
        return Ok(Some(map.to_owned()));
    }
    map_beside_replay(path, startup.map_name(), startup.map_sha256())
}

/// The replay's own folder, then the one above it. A `-SPAWN` launch keeps
/// its map beside `spawn.ini` in the folder it runs in (`resolve_client_map`),
/// and the game writes its replays to `replays/` there.
pub(crate) fn map_beside_replay(
    replay: &Path,
    map_name: &str,
    map_sha256: &str,
) -> Result<Option<String>> {
    // A rooted path's scenario name is only its file name, so a logical
    // name with a directory must keep resolving through the game folder.
    if map_name.contains(['/', '\\']) {
        return Ok(None);
    }
    Ok(replay
        .canonicalize()?
        .ancestors()
        .skip(1)
        .take(2)
        .map(|directory| directory.join(map_name))
        .find(|map| {
            std::fs::read(map)
                .is_ok_and(|bytes| crate::util::sha256::sha256_hex(&bytes) == map_sha256)
        })
        .and_then(|map| map.to_str().map(str::to_owned)))
}

fn parse_replay_args(args: Vec<OsString>) -> Result<AppLaunchMode> {
    let mut args = args.into_iter();
    ensure!(
        args.next().as_deref() == Some(OsStr::new("--replay")),
        "--replay must be first"
    );
    let path = PathBuf::from(args.next().context("--replay needs a replay file")?);
    ensure!(
        args.next().as_deref() == Some(OsStr::new("--ra2-dir")),
        "usage: vera20k --replay <replay.json> --ra2-dir <retail-directory> [--replay-capture <new.png>]"
    );
    let retail_dir = PathBuf::from(args.next().context("--ra2-dir needs a retail directory")?)
        .canonicalize()
        .context("replay retail directory")?;
    ensure!(retail_dir.is_dir(), "replay retail path is not a directory");
    if yrrp::is_recording(&path) {
        let (client_dir, from_list) = recording_options(args)?;
        return Ok(AppLaunchMode::Replay(ReplayLaunchRequest {
            watched: WatchedFile::Recording {
                recorded: Arc::new(RecordedMatch::open(
                    &path,
                    &retail_dir,
                    client_dir.as_deref(),
                )?),
                from_list,
            },
            retail_dir,
            #[cfg(feature = "video")]
            video: None,
        }));
    }
    let capture_output = match args.next() {
        None => None,
        Some(flag) => {
            ensure!(
                flag == OsStr::new("--replay-capture"),
                "unexpected replay argument"
            );
            let output = PathBuf::from(
                args.next()
                    .context("--replay-capture needs a new PNG path")?,
            );
            ensure!(
                output.is_absolute() && output.extension() == Some(OsStr::new("png")),
                "replay capture needs an absolute .png path"
            );
            let parent = output
                .parent()
                .context("replay capture parent")?
                .canonicalize()?;
            ensure!(
                !parent.ancestors().any(|dir| dir.join(".git").exists()),
                "replay capture output must be outside a source checkout"
            );
            let output = parent.join(output.file_name().context("replay capture filename")?);
            ensure!(
                !output.exists() && !output.with_extension("json").exists(),
                "replay capture output already exists"
            );
            Some(output)
        }
    };
    ensure!(args.next().is_none(), "unexpected replay argument");
    let (replay, replay_sha256) = crate::sim::replay::ReplayLog::load_bound(&path)?;
    let map_beside = replay_map_file(&path, &replay)?;
    Ok(AppLaunchMode::Replay(ReplayLaunchRequest {
        watched: WatchedFile::Replay {
            map_beside,
            replay: Arc::new(replay),
            capture_output,
            replay_sha256,
        },
        retail_dir,
        #[cfg(feature = "video")]
        video: None,
    }))
}

/// What may follow `--replay <recording.yrrp> --ra2-dir <directory>`: the
/// client's folder, and whether the Replays page started this copy.
fn recording_options(mut args: impl Iterator<Item = OsString>) -> Result<(Option<PathBuf>, bool)> {
    let mut client_dir = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--client-dir") if client_dir.is_none() => {
                let folder = args
                    .next()
                    .context("--client-dir needs a CnCNet directory")?;
                client_dir = Some(PathBuf::from(folder));
            }
            // The rest is the ordinary launch's own.
            Some(crate::app::restart::FROM_REPLAY_LIST) => return Ok((client_dir, true)),
            Some("--replay-capture") => {
                bail!("--replay-capture does not work with a CnCNet recording")
            }
            _ => bail!(
                "usage: vera20k --replay <recording.yrrp> --ra2-dir <retail-directory> \
                 [--client-dir <cncnet-directory>]"
            ),
        }
    }
    Ok((client_dir, false))
}

/// Parse the hidden replay-to-video harness. Capture values bypass the retail
/// switch table so a path containing `-CD` cannot be eaten by its substring
/// search.
#[cfg(feature = "video")]
fn parse_replay_video_args(args: Vec<OsString>) -> Result<AppLaunchMode> {
    ReplayVideoRequest::parse_args(args, map_beside_replay).map(AppLaunchMode::ReplayVideo)
}

/// Parse the neutral application launch boundary.
///
/// Capture option values bypass the retail switch table. Ordinary arguments
/// pass through that table, then the shell parser rejects anything left over.
/// Tactical capture requires its flag first; malformed vectors never silently
/// open an interactive window.
pub fn parse_launch_args<I>(args: I) -> Result<AppLaunchMode>
where
    I: IntoIterator<Item = OsString>,
{
    let args: Vec<OsString> = args.into_iter().collect();
    // The menus start this run with a map name that must reach it untouched.
    if crate::app::map_picture::is_invocation(args.iter().cloned()) {
        return crate::app::map_picture::parse_args(args).map(AppLaunchMode::MapPicture);
    }
    #[cfg(feature = "video")]
    if args.iter().any(|arg| arg == OsStr::new(REPLAY_VIDEO_FLAG)) {
        return parse_replay_video_args(args);
    }
    if args
        .iter()
        .any(|arg| arg == OsStr::new("--replay") || arg == OsStr::new("--replay-capture"))
    {
        return parse_replay_args(args);
    }
    // Native's table scans every argument, which is safe there because native
    // has no option that takes a following value. VERA's capture modes do, and
    // the `-CD` search is a substring match, so an output path such as
    // `--output out\shell-cd-compare` would have its value silently eaten and
    // the capture parser would then fail pointing at the wrong argument. A
    // capture invocation therefore bypasses the table entirely and reaches its
    // sealed parser byte-for-byte.
    if is_capture_invocation(&args) {
        if args.first() == Some(&OsString::from(TACTICAL_CAPTURE_FLAG)) {
            return parse_tactical_args(args);
        }
        return match shell_capture::parse_launch_args(args)? {
            ShellAppLaunchMode::Interactive => {
                Ok(AppLaunchMode::Interactive(RetailStartupOptions::default()))
            }
            ShellAppLaunchMode::ShellCapture(request) => Ok(AppLaunchMode::ShellCapture(*request)),
        };
    }
    // This is the only process-argument owner for retail startup decisions.
    let (retail_options, args) = consume_retail_switches(args);
    if let Some(exit) = retail_options.exit {
        return Ok(AppLaunchMode::Exit(exit));
    }
    let spawn_count = args
        .iter()
        .filter(|arg| {
            arg.to_str()
                .is_some_and(|arg| arg.eq_ignore_ascii_case("-SPAWN"))
        })
        .count();
    if spawn_count != 0 {
        ensure!(
            spawn_count == 1 && args.len() == 1,
            "-SPAWN cannot be combined with other launch modes or unknown arguments"
        );
        return Ok(AppLaunchMode::Spawn(retail_options));
    }
    match shell_capture::parse_launch_args(args)? {
        ShellAppLaunchMode::Interactive => Ok(AppLaunchMode::Interactive(retail_options)),
        ShellAppLaunchMode::ShellCapture(request) => Ok(AppLaunchMode::ShellCapture(*request)),
    }
}

/// Whether this vector is driving one of the capture harnesses, in which case
/// its option values must reach the sealed parsers untouched.
fn is_capture_invocation(args: &[OsString]) -> bool {
    args.iter().any(|argument| {
        argument == OsStr::new(shell_capture::CAPTURE_FLAG)
            || argument == OsStr::new(TACTICAL_CAPTURE_FLAG)
    })
}

fn parse_tactical_args(args: Vec<OsString>) -> Result<AppLaunchMode> {
    TacticalCaptureRequest::parse_args(args).map(AppLaunchMode::TacticalCapture)
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    /// A script reading the exit code must not take a match that ran off the
    /// recorded one for a good one.
    #[test]
    fn a_recording_that_ran_differently_does_not_exit_with_0() {
        use crate::sim::headless_scenario::recording::RecordingRun;
        // A unit that died or changed hands after the click is no difference.
        let late_orders = recording_exit_code(&RecordingRun {
            object_orders: 9,
            unknown_objects: 1,
            foreign_objects: 1,
            ..RecordingRun::default()
        });
        assert_eq!(late_orders, 0);
        let checksums = |checksums, first_difference| {
            recording_exit_code(&RecordingRun {
                frames: 9,
                checksums,
                first_difference,
                ..RecordingRun::default()
            })
        };
        let codes = [
            checksums(9, None),
            checksums(9, Some(Default::default())),
            // Without them nothing was compared.
            checksums(8, None),
            checksums(0, None),
        ];
        assert_eq!(codes, [0, 1, 1, 1]);
    }

    #[test]
    fn version_dispatch_is_strict_and_only_first() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(try_version(args(&["-WIN", "--version"])).is_none());
        assert!(try_version(args(&["--probe", "--version"])).is_none());
        assert!(
            try_version(args(&["--version", "--extra"]))
                .unwrap()
                .is_err()
        );
        assert!(
            try_probe(args(&["--probe", "--version", "--no-mod"]))
                .unwrap()
                .is_err()
        );
        assert!(
            try_probe(args(&["--probe", "--map", "m.ini", "--version"]))
                .unwrap()
                .is_err()
        );
        assert!(
            try_probe(args(&["--probe", "--version", "--lang", "zh-CN"]))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn headless_command_routes_only_the_launcher_commands() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        let version = headless_command(args(&["--version"])).unwrap().unwrap();
        assert_eq!(
            version,
            headless_command(args(&["--probe", "--version"]))
                .unwrap()
                .unwrap()
        );
        assert!(headless_command(args(&["--version", "--extra"])).unwrap().is_err());
        assert!(headless_command(args(&["--generate-map"])).unwrap().is_err());
        assert!(headless_command(args(&["-SPAWN"])).is_none());
        assert!(headless_command(Vec::new()).is_none());
    }

    #[test]
    fn generate_map_takes_one_input_and_an_output() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(try_generate_map(args(&["--probe"])).is_none());
        for bad in [
            &["--code", "VR1-A"][..],
            &["--output", "m.yrm"],
            &["--code", "VR1-A", "--sed", "s.sed", "--output", "m.yrm"],
            &["--code", "VR1-A", "--output"],
            &["--code", "VR1-A", "--output", "m.yrm", "--map", "x"],
        ] {
            assert!(
                parse_generate_map_args(args(bad).into_iter()).is_err(),
                "{bad:?}"
            );
        }
        assert_eq!(
            parse_generate_map_args(args(&["--output", "m.yrm", "--sed", "s.sed"]).into_iter())
                .unwrap(),
            (
                GenerateMapInput::Sed(PathBuf::from("s.sed")),
                PathBuf::from("m.yrm")
            )
        );
    }

    /// docs/en/spawn.md "Online rooms": the probe reads a room file, and
    /// fetches its official rules only from a lobby it is given.
    #[test]
    fn probe_takes_a_room_and_the_lobby_that_has_its_rules() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            parse_probe_args(
                args(&[
                    "--room",
                    "room.json",
                    "--map",
                    "spawnmap.ini",
                    "--service-url",
                    "https://lobby.example"
                ])
                .into_iter()
            )
            .unwrap(),
            ProbeArgs {
                ra2_dir: None,
                map: Some("spawnmap.ini".into()),
                room: Some("room.json".into()),
                service_url: Some("https://lobby.example".into()),
                lang: None,
                start: None,
                art_check: false,
            }
        );
        assert_eq!(
            parse_probe_args(args(&["--lang", " zh-CN "]).into_iter()).unwrap(),
            ProbeArgs {
                lang: Some("zh-CN".into()),
                ..ProbeArgs::default()
            }
        );
        assert_eq!(
            parse_probe_args(args(&["--lang", "qps-ploc"]).into_iter()).unwrap(),
            ProbeArgs {
                lang: Some("qps-ploc".into()),
                ..ProbeArgs::default()
            }
        );
        assert_eq!(
            parse_probe_args(args(&["--room", "room.json"]).into_iter()).unwrap(),
            ProbeArgs {
                room: Some("room.json".into()),
                ..ProbeArgs::default()
            }
        );
        // docs/en/spawn.md "Start probe" and "Art check".
        assert_eq!(
            parse_probe_args(args(&["--ra2-dir", "game", "--start", "spawn.ini"]).into_iter())
                .unwrap(),
            ProbeArgs {
                ra2_dir: Some("game".into()),
                start: Some("spawn.ini".into()),
                ..ProbeArgs::default()
            }
        );
        assert_eq!(
            parse_probe_args(args(&["--art-check"]).into_iter()).unwrap(),
            ProbeArgs {
                art_check: true,
                ..ProbeArgs::default()
            }
        );
        for bad in [
            &["--start"][..],
            &["--start", "a.ini", "--start", "b.ini"],
            &["--start", "spawn.ini", "--art-check"],
            &["--art-check", "--art-check"],
            &["--start", "spawn.ini", "--map", "spawnmap.ini"],
            &["--art-check", "--room", "room.json"],
            &["--start", "spawn.ini", "--lang", "zh-CN"],
        ] {
            assert!(parse_probe_args(args(bad).into_iter()).is_err(), "{bad:?}");
        }
        for bad in [
            &["--service-url", "https://lobby.example"][..],
            &["--room"],
            &["--room", "a.json", "--room", "b.json"],
            &["--rooms", "room.json"],
            &["--lang"],
            &["--lang", ""],
            &["--lang", "   "],
            &["--lang", "--room"],
            &["--lang", "--help"],
            &["--lang", "-ra2"],
            &["--lang", "zh CN"],
            &["--lang", "en\nzh"],
            &["--lang", "en", "--lang", "zh-CN"],
        ] {
            assert!(parse_probe_args(args(bad).into_iter()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn standalone_replay_dispatch_is_strict_and_does_not_enter_interactive_startup() {
        assert!(try_replay_verify([OsString::from("-WIN")]).is_none());
        assert!(
            try_replay_verify([OsString::from("--replay-verify")])
                .unwrap()
                .is_err()
        );
        let bad = ["--replay-verify", "record.json", "--password", "unused"];
        assert!(
            try_replay_verify(bad.into_iter().map(OsString::from))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    #[ignore = "requires installed retail assets"]
    fn checkpoint_plays_from_local_history() {
        crate::test_fixture::on_game_stack(|| {
            use crate::app::{match_diagnostics::MatchDiagnosticsState, recent_replays};
            use crate::headless_scenario as headless;
            use crate::sim::replay::{ReplayLaunchInput, SkirmishCheckpoint};
            use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

            let retail = PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
            let map = "XMP03T4.MAP";
            let launch =
                headless::battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
            let mut scene = headless::load_session(&retail, map, 1, launch.clone()).unwrap();
            let log =
                headless::record_authored_match(&mut scene, ReplayLaunchInput::Slots(&launch), 5)
                    .unwrap();
            let start = log.checkpoint(&mut scene.runtime.simulation).unwrap();
            let fresh =
                headless::load_replay_start(&retail, map, start.standalone_startup().unwrap())
                    .unwrap();
            let checkpoint = SkirmishCheckpoint::bind(
                fresh.runtime,
                start,
                &fresh.source,
                fresh.map.ini.content_hash(),
            )
            .unwrap();
            let (recorded, replay) = headless::record_checkpoint(&checkpoint, 6).unwrap();
            let root = test_directory("checkpoint");
            let path = root.join("replay_tick11_123.json");
            replay
                .write_json(&mut std::fs::File::create(&path).unwrap())
                .unwrap();
            let entries = recent_replays::list(&root, None);
            assert_eq!(entries.len(), 1);
            let AppLaunchMode::Replay(ReplayLaunchRequest {
                watched:
                    WatchedFile::Replay {
                        replay,
                        replay_sha256,
                        ..
                    },
                ..
            }) = parse_launch_args([
                OsString::from("--replay"),
                entries[0].path.clone().into_os_string(),
                OsString::from("--ra2-dir"),
                retail.clone().into_os_string(),
            ])
            .unwrap() else {
                panic!("expected replay playback")
            };
            let mut loaded =
                headless::load_replay_start(&retail, map, replay.standalone_startup().unwrap())
                    .unwrap();
            crate::sim::replay::prepare_authored_replay_world(&mut loaded.runtime.simulation);
            let mut client = MatchDiagnosticsState::default();
            client.begin_playback(replay, None, replay_sha256);
            client
                .install_playback(
                    &mut loaded.runtime,
                    &loaded.source,
                    loaded.map.ini.content_hash(),
                )
                .unwrap();
            assert_eq!(loaded.sim().session().tick(), 5);
            while client.playback_can_advance() {
                client
                    .playback_and_observations_mut()
                    .0
                    .unwrap()
                    .advance(
                        &mut loaded.runtime,
                        &mut crate::sim::world::FrameEffects::empty(),
                    )
                    .unwrap();
            }
            let result = client
                .playback_verification(&loaded.runtime)
                .unwrap()
                .unwrap();
            assert_eq!(result.checked_hashes, 6);
            assert_eq!(result.final_state_hash, recorded.simulation.state_hash());
            std::fs::remove_dir_all(root).unwrap();
        });
    }

    #[test]
    fn a_recording_takes_the_clients_folder_and_the_former_launch() {
        let read = |args: &[&str]| recording_options(args.iter().map(OsString::from));
        assert_eq!(read(&[]).unwrap(), (None, false));
        let client = Some(PathBuf::from("/client"));
        assert_eq!(
            read(&["--client-dir", "/client"]).unwrap(),
            (client.clone(), false)
        );
        // The former launch's arguments are not this one's.
        let marker = crate::app::restart::FROM_REPLAY_LIST;
        let former = ["--client-dir", "/client", marker, "-ra2", "--client-dir"];
        assert_eq!(read(&former).unwrap(), (client, true));
        assert_eq!(read(&[marker]).unwrap(), (None, true));
        for wrong in [
            &["--client-dir"][..],
            &["--client-dir", "a", "--client-dir", "b"],
            &["-ra2"],
        ] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
        let capture = read(&["--replay-capture", "a.png"]).unwrap_err();
        assert!(capture.to_string().contains("--replay-capture"));
    }

    /// The file's own reader answers for a recording, whatever its case.
    #[test]
    fn a_recording_that_cannot_be_read_is_refused_at_launch() {
        use crate::sim::replay::yrrp::RecordingError;

        let root = test_directory("replay-yrrp");
        let path = root.join("match.YRRP");
        std::fs::write(&path, b"none").unwrap();
        let error = parse_launch_args([
            OsString::from("--replay"),
            path.into_os_string(),
            OsString::from("--ra2-dir"),
            root.clone().into_os_string(),
        ])
        .unwrap_err();
        assert!(
            error.downcast_ref::<RecordingError>().is_some(),
            "{error:#}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rendered_replay_routes_exact_values_and_requires_standalone_startup_and_new_output() {
        let root = test_directory("replay-cd-values");
        let path = root.join("record-cd.json");
        let log = crate::sim::replay::ReplayLog::new(crate::sim::replay::ReplayHeader {
            version: crate::sim::replay::REPLAY_VERSION,
            tick_hz: 45,
            seed: 7,
            map_name: "XMP03T4.MAP".into(),
            rules_hash: 0,
            pixel_conversion_bounds: Default::default(),
        });
        std::fs::write(&path, serde_json::to_vec(&log).unwrap()).unwrap();
        let mut args = vec![
            OsString::from("--replay"),
            path.into_os_string(),
            OsString::from("--ra2-dir"),
            root.clone().into_os_string(),
        ];
        assert!(
            parse_launch_args(args.clone())
                .unwrap_err()
                .to_string()
                .contains("no standalone startup")
        );
        let output = root.join("capture.png");
        std::fs::write(&output, b"preserve").unwrap();
        args.extend([
            OsString::from("--replay-capture"),
            output.clone().into_os_string(),
        ]);
        assert!(
            parse_launch_args(args)
                .unwrap_err()
                .to_string()
                .contains("already exists")
        );
        assert_eq!(std::fs::read(output).unwrap(), b"preserve");
        assert!(parse_launch_args([OsString::from("--replay-capture")]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_replay_uses_the_map_beside_it_only_when_present() {
        let root = test_directory("replay-map-beside");
        let replay = root.join("replay.json");
        std::fs::write(&replay, b"{}").unwrap();
        let sha256 = crate::util::sha256::sha256_hex(b"map");
        assert_eq!(
            map_beside_replay(&replay, "spawnmap.ini", &sha256).unwrap(),
            None
        );
        std::fs::create_dir(root.join("Maps")).unwrap();
        std::fs::write(root.join("Maps/spawnmap.ini"), b"map").unwrap();
        assert_eq!(
            map_beside_replay(&replay, "Maps/spawnmap.ini", &sha256).unwrap(),
            None
        );
        let map = root.join("spawnmap.ini");
        std::fs::write(&map, b"other").unwrap();
        assert_eq!(
            map_beside_replay(&replay, "spawnmap.ini", &sha256).unwrap(),
            None
        );
        std::fs::write(&map, b"map").unwrap();
        let found = map_beside_replay(&replay, "spawnmap.ini", &sha256)
            .unwrap()
            .unwrap();
        assert_eq!(PathBuf::from(found), map.canonicalize().unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A `-SPAWN` game saves its replay to `replays/` in the folder that
    /// holds its `spawnmap.ini`; two folders up is not searched.
    #[test]
    fn a_spawn_games_replay_finds_the_map_in_the_folder_above() {
        let root = test_directory("replay-map-above");
        std::fs::create_dir_all(root.join("game/replays")).unwrap();
        let replay = root.join("game/replays/replay_tick90_1.json");
        std::fs::write(&replay, b"{}").unwrap();
        let sha256 = crate::util::sha256::sha256_hex(b"map");
        std::fs::write(root.join("spawnmap.ini"), b"map").unwrap();
        assert_eq!(
            map_beside_replay(&replay, "spawnmap.ini", &sha256).unwrap(),
            None
        );
        let map = root.join("game/spawnmap.ini");
        std::fs::write(&map, b"map").unwrap();
        let found = map_beside_replay(&replay, "spawnmap.ini", &sha256)
            .unwrap()
            .unwrap();
        assert_eq!(PathBuf::from(found), map.canonicalize().unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn test_directory(label: &str) -> PathBuf {
        let sequence = TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "vera20k-tactical-launch-{label}-{}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).expect("create test directory");
        // macOS keeps the temp dir under `/var`, a symlink to `/private/var`,
        // which the tactical output guard rightly refuses; test the resolved path.
        #[cfg(unix)]
        let directory = std::fs::canonicalize(&directory).expect("canonical test directory");
        directory
    }

    fn tactical_args(output: &Path) -> Vec<OsString> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        vec![
            TACTICAL_CAPTURE_FLAG.into(),
            crate::app::diagnostics::tactical_capture::request::CHECKPOINT_RADAR_ONLINE_V2.into(),
            "--profile".into(),
            root.join("tools/tactical_certification/profiles/soviet-radar-online-v3.json")
                .into_os_string(),
            "--contract".into(),
            root.join("src/app/diagnostics/tactical_capture/contract.v2.json")
                .into_os_string(),
            "--output".into(),
            output.as_os_str().to_owned(),
        ]
    }

    #[test]
    fn map_observation_routes_through_tactical_capture_and_refuses_radar_profile() {
        let parent = test_directory("map-observe");
        let output = parent.join("capture");
        let mut args = tactical_args(&output);
        args[1] = "map-observe-v1".into();
        assert!(parse_launch_args(args.clone()).is_err());
        args[3] = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tools/map_observation.example.json")
            .into_os_string();
        let AppLaunchMode::TacticalCapture(request) = parse_launch_args(args.clone()).unwrap()
        else {
            panic!("wrong capture lifecycle");
        };
        assert_eq!(
            request.checkpoint(),
            TacticalCaptureCheckpoint::MapObserveV1
        );
        assert_eq!(request.map_ticks(), Some(30));
        assert!(!request.is_radar_profile());
        assert_eq!(request.ares_setting(), None);
        assert_eq!(request.phobos_setting(), None);
        let mut off = args.clone();
        off.extend(["--ares".into(), "off".into(), "--phobos".into(), "on".into()]);
        let AppLaunchMode::TacticalCapture(request) = parse_launch_args(off.clone()).unwrap()
        else {
            panic!("wrong capture lifecycle");
        };
        assert_eq!(
            request.ares_setting(),
            Some(crate::util::ares_launch::AresSetting::Off)
        );
        assert_eq!(
            request.phobos_setting(),
            Some(crate::util::phobos_launch::PhobosSetting::On)
        );
        off.extend(["--ares".into(), "On".into()]);
        assert!(parse_launch_args(off).is_err());
        let mut bad_phobos = args.clone();
        bad_phobos.extend([
            "--phobos".into(),
            "on".into(),
            "--phobos".into(),
            "off".into(),
        ]);
        assert!(parse_launch_args(bad_phobos).is_err());

        let mut probe_args = vec![
            OsString::from("--ares"),
            OsString::from("on"),
            OsString::from("--phobos"),
            OsString::from("off"),
            OsString::from("--art-check"),
        ];
        assert_eq!(
            take_probe_setting(
                &mut probe_args,
                "--ares",
                crate::util::ares_launch::AresSetting::parse,
            )
            .unwrap(),
            Some(crate::util::ares_launch::AresSetting::On)
        );
        assert_eq!(
            take_probe_setting(
                &mut probe_args,
                "--phobos",
                crate::util::phobos_launch::PhobosSetting::parse,
            )
            .unwrap(),
            Some(crate::util::phobos_launch::PhobosSetting::Off)
        );
        assert_eq!(probe_args, vec![OsString::from("--art-check")]);
        assert!(
            take_probe_setting(
                &mut vec![OsString::from("--phobos"), OsString::from("maybe")],
                "--phobos",
                crate::util::phobos_launch::PhobosSetting::parse,
            )
            .is_err()
        );
        std::fs::create_dir(&output).unwrap();
        assert!(parse_launch_args(args).is_err());
        std::fs::remove_dir(&output).unwrap();
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn check_game_data_cli_routes_to_report_writer_and_rejects_missing_output_dir() {
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new(
            "installer-launch-flag",
        );
        let source = crate::test_fixture::checkout_root().join(".github/release/windows/test-game");
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "README.md" {
                std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
            }
        }
        let report_dir =
            crate::assets::asset_manager::test_support::TestDirectory::new("installer-launch-out");
        let code = try_game_data_check([
            "--check-game-data".into(),
            dir.path().as_os_str().to_owned(),
            report_dir.path().as_os_str().to_owned(),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(code, 0);
        assert!(
            std::fs::read_to_string(report_dir.path().join("required.txt"))
                .unwrap()
                .is_empty()
        );
        assert!(
            try_game_data_check([
                "--check-game-data".into(),
                dir.path().as_os_str().to_owned(),
            ])
            .unwrap()
            .is_err()
        );
    }
}
