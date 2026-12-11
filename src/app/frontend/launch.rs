//! Neutral top-level launch dispatch for interactive and capture modes.
//!
//! Capture vectors reach their sealed parsers unchanged. Interactive arguments
//! pass through the retail switch table before shell dispatch. This module
//! owns only mode routing and the strict tactical profile/contract/output
//! boundary.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::app::diagnostics::shell_capture::{
    self, AppLaunchMode as ShellAppLaunchMode, ShellCaptureRequest,
};
use crate::app::diagnostics::tactical_capture::profile::{
    CHECKPOINT_RADAR_ONLINE_V2, SealedJsonFile, TacticalCaptureContract, TacticalCaptureProfile,
    validate_new_output_directory,
};
use crate::app::frontend::startup_options::{
    RetailStartupOptions, StartupExit, consume_retail_switches,
};
use crate::skirmish_launch::SkirmishLaunchSession;

use crate::app::diagnostics::tactical_capture::session::MapCaptureProfile;

const TACTICAL_CAPTURE_FLAG: &str = "--tactical-capture";
/// Hidden replay-to-video run; its values are sealed from the retail switch
/// table just like the capture harnesses'. Built only with `--features video`.
#[cfg(feature = "video")]
const REPLAY_VIDEO_FLAG: &str = "--replay-video";
#[cfg(feature = "video")]
const REPLAY_VIDEO_USAGE: &str = "\
usage: vera20k --replay-video --replay <replay.json> --ra2-dir <retail-directory> \
--out <new.mp4> [--width <px>] [--height <px>] [--every <ticks>] \
[--max-ticks <n>] [--ffmpeg <program>] [--full-map] \
[--hide-ui] [--hide-cursor]";

/// Standalone replay verification runs before window, audio, profile or online
/// service startup. Retail bytes are opened read-only by the existing loader.
pub fn try_replay_verify<I>(args: I) -> Option<Result<i32>>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    if args.next().as_deref() != Some(OsStr::new("--replay-verify")) {
        return None;
    }
    Some((|| {
        let path = PathBuf::from(args.next().context("--replay-verify needs a replay file")?);
        ensure!(
            args.next().as_deref() == Some(OsStr::new("--ra2-dir")),
            "usage: vera20k --replay-verify <replay.json> --ra2-dir <retail-directory>"
        );
        let retail_dir = PathBuf::from(args.next().context("--ra2-dir needs a retail directory")?);
        ensure!(
            args.next().is_none(),
            "unexpected replay verification argument"
        );
        let replay = crate::sim::replay::ReplayLog::load(&path)?;
        let map_sha256 = replay.standalone_startup()?.map_sha256();
        let map_beside = map_beside_replay(&path, &replay.header.map_name, map_sha256)?;
        let receipt =
            crate::headless_scenario::verify_replay(&retail_dir, &replay, map_beside.as_deref())?;
        println!("{}", serde_json::to_string(&receipt)?);
        Ok(0)
    })())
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
/// <Auto|On|Off>` the Ares setting spawn.ini's `[Settings] Ares=` will, and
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
        let ares = match args.iter().position(|arg| arg == OsStr::new("--ares")) {
            Some(at) => {
                let setting = args
                    .get(at + 1)
                    .and_then(|value| value.to_str())
                    .and_then(crate::util::ares_launch::AresSetting::parse)
                    .context("\"--ares\" needs Auto, On or Off")?;
                args.drain(at..=at + 1);
                Some(setting)
            }
            None => None,
        };
        let probe = parse_probe_args(args.into_iter())?;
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
            probe.room.as_deref(),
            service_url,
            probe.lang.as_deref(),
        )?;
        Ok(serde_json::to_string(&report)?)
    })())
}

/// `--probe`'s paths and options: the game folder, the map, an optional
/// interface language tag, and an online room with the lobby to fetch its
/// official rules from (docs/en/spawn.md "Online rooms").
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Default, PartialEq)]
struct ProbeArgs {
    ra2_dir: Option<PathBuf>,
    map: Option<PathBuf>,
    room: Option<PathBuf>,
    service_url: Option<PathBuf>,
    lang: Option<String>,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn parse_probe_args(args: impl Iterator<Item = OsString>) -> Result<ProbeArgs> {
    const USAGE: &str = "usage: vera20k --probe [--ra2-dir <retail-directory>] [--map <map-file>] [--lang <tag>] [--room <room-file> [--service-url <lobby>]]";
    let mut args = args;
    let mut probe = ProbeArgs::default();
    while let Some(flag) = args.next() {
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
    /// CnCNet's offline launch contract; configuration is read before creating a window.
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
    pub(crate) replay: std::sync::Arc<crate::sim::replay::ReplayLog>,
    pub(crate) retail_dir: PathBuf,
    pub(crate) capture_output: Option<PathBuf>,
    pub(crate) replay_sha256: String,
    /// The recorded map beside the replay file or one folder up: a -SPAWN
    /// game's map exists in no game folder. A file with other bytes is ignored.
    pub(crate) map_beside: Option<String>,
    /// A hidden replay-video launch reuses this request for its retail folder;
    /// its own session owns the encoder and the frame loop.
    #[cfg(feature = "video")]
    pub(crate) video: Option<ReplayVideoRequest>,
}

/// Sealed options of `--replay-video`. The replay bytes and the map are the
/// same ones the visible replay launch resolves; only the output differs.
#[cfg(feature = "video")]
#[derive(Debug, Clone)]
pub struct ReplayVideoRequest {
    pub(crate) replay: std::sync::Arc<crate::sim::replay::ReplayLog>,
    /// The `--replay` file's name, printed in the watermark. The log itself
    /// has no path.
    pub(crate) replay_name: String,
    pub(crate) retail_dir: PathBuf,
    pub(crate) map_beside: Option<String>,
    pub(crate) replay_sha256: String,
    pub(crate) output: PathBuf,
    pub(crate) ffmpeg: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Recorded ticks between retained frames. The output rate is the
    /// replay's own tick rate divided by this number.
    pub(crate) every: u32,
    pub(crate) max_ticks: Option<u64>,
    /// Frame the whole playable map instead of following the recorded camera.
    pub(crate) full_map: bool,
    /// Omit the sidebar, command bar and other screen-fixed HUD from frames.
    pub(crate) hide_ui: bool,
    /// Omit the in-game software cursor from frames.
    pub(crate) hide_cursor: bool,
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
    let map_sha256 = replay.standalone_startup()?.map_sha256();
    let map_beside = map_beside_replay(&path, &replay.header.map_name, map_sha256)?;
    Ok(AppLaunchMode::Replay(ReplayLaunchRequest {
        map_beside,
        replay: std::sync::Arc::new(replay),
        retail_dir,
        capture_output,
        replay_sha256,
        #[cfg(feature = "video")]
        video: None,
    }))
}

/// Parse the hidden replay-to-video harness. Capture values bypass the retail
/// switch table so a path containing `-CD` cannot be eaten by its substring
/// search.
#[cfg(feature = "video")]
fn parse_replay_video_args(args: Vec<OsString>) -> Result<AppLaunchMode> {
    let mut args = args.into_iter();
    ensure!(
        args.next().as_deref() == Some(OsStr::new(REPLAY_VIDEO_FLAG)),
        "--replay-video must be first; {REPLAY_VIDEO_USAGE}"
    );
    let mut replay = None;
    let mut retail_dir = None;
    let mut output = None;
    let mut ffmpeg = "ffmpeg".to_owned();
    let mut width = 1920_u32;
    let mut height = 1080_u32;
    let mut every = 3_u32;
    let mut max_ticks = None;
    let mut full_map = false;
    let mut hide_ui = false;
    let mut hide_cursor = false;
    let number = |flag: &str, value: OsString| -> Result<u64> {
        let text = value
            .to_str()
            .with_context(|| format!("{flag} must be UTF-8"))?;
        text.parse()
            .with_context(|| format!("{flag} must be a number"))
    };
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--replay") => {
                let value = PathBuf::from(args.next().context("--replay needs a file")?);
                ensure!(
                    replay.replace(value).is_none(),
                    "duplicate --replay; {REPLAY_VIDEO_USAGE}"
                );
            }
            Some("--ra2-dir") => {
                let value = PathBuf::from(args.next().context("--ra2-dir needs a directory")?);
                ensure!(
                    retail_dir.replace(value).is_none(),
                    "duplicate --ra2-dir; {REPLAY_VIDEO_USAGE}"
                );
            }
            Some("--out") => {
                let value = PathBuf::from(args.next().context("--out needs a new .mp4 file")?);
                ensure!(
                    output.replace(value).is_none(),
                    "duplicate --out; {REPLAY_VIDEO_USAGE}"
                );
            }
            Some("--ffmpeg") => {
                let value = args.next().context("--ffmpeg needs a program name")?;
                ffmpeg = value.to_str().context("--ffmpeg must be UTF-8")?.to_owned();
            }
            Some("--width") => {
                let value = number("--width", args.next().context("--width needs a number")?)?;
                width = u32::try_from(value).context("--width is too large")?;
            }
            Some("--height") => {
                let value = number("--height", args.next().context("--height needs a number")?)?;
                height = u32::try_from(value).context("--height is too large")?;
            }
            Some("--every") => {
                let value = number("--every", args.next().context("--every needs a number")?)?;
                every = u32::try_from(value).context("--every is too large")?;
            }
            Some("--max-ticks") => {
                let value = number(
                    "--max-ticks",
                    args.next().context("--max-ticks needs a number")?,
                )?;
                ensure!(
                    max_ticks.replace(value).is_none(),
                    "duplicate --max-ticks; {REPLAY_VIDEO_USAGE}"
                );
            }
            Some("--full-map") => {
                ensure!(!full_map, "duplicate --full-map; {REPLAY_VIDEO_USAGE}");
                full_map = true;
            }
            Some("--hide-ui") => {
                ensure!(!hide_ui, "duplicate --hide-ui; {REPLAY_VIDEO_USAGE}");
                hide_ui = true;
            }
            Some("--hide-cursor") => {
                ensure!(
                    !hide_cursor,
                    "duplicate --hide-cursor; {REPLAY_VIDEO_USAGE}"
                );
                hide_cursor = true;
            }
            Some("--help") | Some("-h") => bail!("{REPLAY_VIDEO_USAGE}"),
            _ => bail!("unexpected replay-video argument {flag:?}; {REPLAY_VIDEO_USAGE}"),
        }
    }
    let path = replay.context(REPLAY_VIDEO_USAGE)?;
    let retail_dir = retail_dir
        .context(REPLAY_VIDEO_USAGE)?
        .canonicalize()
        .context("replay video retail directory")?;
    ensure!(
        retail_dir.is_dir(),
        "replay video retail path is not a directory"
    );
    let output = output.context(REPLAY_VIDEO_USAGE)?;
    ensure!(
        output.is_absolute() && output.extension() == Some(OsStr::new("mp4")),
        "--out must be an absolute .mp4 path; {REPLAY_VIDEO_USAGE}"
    );
    let parent = output
        .parent()
        .context("video output parent")?
        .canonicalize()
        .context("video output parent")?;
    ensure!(
        !parent.ancestors().any(|dir| dir.join(".git").exists()),
        "video output must be outside a source checkout"
    );
    ensure!(
        !output.exists(),
        "video output already exists: {}",
        output.display()
    );
    ensure!(!ffmpeg.is_empty(), "--ffmpeg needs a program name");
    ensure!(
        width > 0 && height > 0 && width <= 8192 && height <= 8192,
        "video dimensions must be within 1..8192"
    );
    ensure!(
        width % 2 == 0 && height % 2 == 0,
        "video dimensions must be even for yuv420p"
    );
    ensure!(
        every > 0 && every <= 1000,
        "--every must be between 1 and 1000"
    );
    ensure!(
        max_ticks.is_none_or(|n| n > 0),
        "--max-ticks must be positive"
    );
    let (replay_log, replay_sha256) = crate::sim::replay::ReplayLog::load_bound(&path)?;
    let tick_hz = replay_log.header.tick_hz;
    ensure!(
        tick_hz > 0 && tick_hz % every == 0,
        "--every {every} does not divide the replay's {tick_hz} Hz tick rate"
    );
    let map_sha256 = replay_log.standalone_startup()?.map_sha256();
    let map_beside = map_beside_replay(&path, &replay_log.header.map_name, map_sha256)?;
    let replay_name = path
        .file_name()
        .context("--replay must name a file")?
        .to_string_lossy()
        .into_owned();
    Ok(AppLaunchMode::ReplayVideo(ReplayVideoRequest {
        replay: std::sync::Arc::new(replay_log),
        replay_name,
        retail_dir,
        map_beside,
        replay_sha256,
        output: parent.join(output.file_name().context("video output filename")?),
        ffmpeg,
        width,
        height,
        every,
        max_ticks,
        full_map,
        hide_ui,
        hide_cursor,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TacticalCaptureCheckpoint {
    RadarOnlineV2,
    MapObserveV1,
}

impl TacticalCaptureCheckpoint {
    fn parse(value: &str) -> Result<Self> {
        match value {
            CHECKPOINT_RADAR_ONLINE_V2 => Ok(Self::RadarOnlineV2),
            "map-observe-v1" => Ok(Self::MapObserveV1),
            _ => bail!("unsupported tactical-capture checkpoint {value:?}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RadarOnlineV2 => CHECKPOINT_RADAR_ONLINE_V2,
            Self::MapObserveV1 => "map-observe-v1",
        }
    }
}

#[derive(Debug, Clone)]
enum CaptureProfile {
    Radar(Box<SealedJsonFile<TacticalCaptureProfile>>),
    Map(Box<SealedJsonFile<MapCaptureProfile>>),
}

#[derive(Debug, Clone)]
pub struct TacticalCaptureRequest {
    checkpoint: TacticalCaptureCheckpoint,
    profile: CaptureProfile,
    contract: SealedJsonFile<TacticalCaptureContract>,
    output_dir: PathBuf,
    /// `--ares`: the Ares setting this start uses, as a `-SPAWN` launch's
    /// `[Settings] Ares=` gives one; a capture reads no VERA.INI.
    ares: Option<crate::util::ares_launch::AresSetting>,
}

impl TacticalCaptureRequest {
    pub fn checkpoint(&self) -> TacticalCaptureCheckpoint {
        self.checkpoint
    }

    pub(crate) fn ares_setting(&self) -> Option<crate::util::ares_launch::AresSetting> {
        self.ares
    }

    pub(crate) fn profile(&self) -> Result<&TacticalCaptureProfile> {
        Ok(&self.sealed_profile()?.value)
    }

    pub(crate) fn sealed_profile(&self) -> Result<&SealedJsonFile<TacticalCaptureProfile>> {
        match &self.profile {
            CaptureProfile::Radar(profile) => Ok(profile),
            CaptureProfile::Map(_) => bail!("radar profile requested for map observation"),
        }
    }

    pub(crate) fn map_profile(&self) -> Option<&SealedJsonFile<MapCaptureProfile>> {
        match &self.profile {
            CaptureProfile::Map(profile) => Some(profile),
            CaptureProfile::Radar(_) => None,
        }
    }

    pub(crate) fn seed(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.launch.seed,
            CaptureProfile::Map(p) => p.value.seed,
        }
    }

    pub(crate) fn child_timeout_seconds(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.budgets.child_timeout_seconds,
            CaptureProfile::Map(p) => p.value.timeout_seconds,
        }
    }

    pub(crate) fn post_l0_timeout_seconds(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.budgets.post_l0_timeout_seconds,
            CaptureProfile::Map(p) => p.value.timeout_seconds,
        }
    }

    pub(crate) fn sealed_contract(&self) -> &SealedJsonFile<TacticalCaptureContract> {
        &self.contract
    }

    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    pub fn width(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.capture.output_width,
            CaptureProfile::Map(p) => p.value.width,
        }
    }

    pub fn height(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.capture.output_height,
            CaptureProfile::Map(p) => p.value.height,
        }
    }

    pub(crate) fn launch_session(&self) -> SkirmishLaunchSession {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.launch_session(),
            CaptureProfile::Map(p) => p.value.launch.clone(),
        }
    }

    pub fn validate_runtime_environment(&self) -> Result<()> {
        self.contract.value.validate_environment()
    }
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
            ShellAppLaunchMode::ShellCapture(request) => Ok(AppLaunchMode::ShellCapture(request)),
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
        ShellAppLaunchMode::ShellCapture(request) => Ok(AppLaunchMode::ShellCapture(request)),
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
    let mut args = args.into_iter();
    let first = args.next().context("missing tactical-capture flag")?;
    ensure!(
        first == TACTICAL_CAPTURE_FLAG,
        "internal tactical dispatch mismatch"
    );
    let checkpoint_text = next_utf8(&mut args, "checkpoint after --tactical-capture")?;
    let checkpoint = TacticalCaptureCheckpoint::parse(&checkpoint_text)?;
    let mut profile_path = None;
    let mut contract_path = None;
    let mut output_dir = None;
    let mut ares = None;

    while let Some(flag) = args.next() {
        let flag = flag
            .into_string()
            .map_err(|_| anyhow::anyhow!("tactical-capture option name is not valid UTF-8"))?;
        match flag.as_str() {
            "--profile" => set_once(
                &mut profile_path,
                PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing value after --profile"))?,
                ),
                "--profile",
            )?,
            "--contract" => set_once(
                &mut contract_path,
                PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing value after --contract"))?,
                ),
                "--contract",
            )?,
            "--output" => set_once(
                &mut output_dir,
                PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing value after --output"))?,
                ),
                "--output",
            )?,
            "--ares" => set_once(
                &mut ares,
                crate::util::ares_launch::AresSetting::parse(&next_utf8(
                    &mut args,
                    "value after --ares",
                )?)
                .context("\"--ares\" needs Auto, On or Off")?,
                "--ares",
            )?,
            _ => bail!("unknown tactical-capture option {flag:?}"),
        }
    }

    let profile_path = profile_path.context("missing required --profile")?;
    let contract_path = contract_path.context("missing required --contract")?;
    let output_dir = output_dir.context("missing required --output")?;
    let profile = match checkpoint {
        TacticalCaptureCheckpoint::RadarOnlineV2 => {
            let profile = TacticalCaptureProfile::load_strict(&profile_path)?;
            ensure!(
                profile.value.checkpoint == checkpoint.as_str(),
                "profile checkpoint differs"
            );
            CaptureProfile::Radar(Box::new(profile))
        }
        TacticalCaptureCheckpoint::MapObserveV1 => {
            CaptureProfile::Map(Box::new(MapCaptureProfile::load(&profile_path)?))
        }
    };
    let contract = TacticalCaptureContract::load_external(&contract_path)?;
    if let CaptureProfile::Radar(profile) = &profile {
        ensure!(
            profile.value.budgets.absolute_timeout_max_seconds
                == contract.value.absolute_max_child_timeout_seconds,
            "profile and contract absolute timeout maxima differ"
        );
    }
    validate_new_output_directory(&output_dir)?;

    Ok(AppLaunchMode::TacticalCapture(TacticalCaptureRequest {
        checkpoint,
        profile,
        contract,
        output_dir,
        ares,
    }))
}

fn next_utf8<I>(args: &mut I, what: &str) -> Result<String>
where
    I: Iterator<Item = OsString>,
{
    args.next()
        .ok_or_else(|| anyhow::anyhow!("missing {what}"))?
        .into_string()
        .map_err(|_| anyhow::anyhow!("{what} is not valid UTF-8"))
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<()> {
    ensure!(slot.is_none(), "duplicate tactical-capture option {flag}");
    *slot = Some(value);
    Ok(())
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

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
            CHECKPOINT_RADAR_ONLINE_V2.into(),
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
        assert_eq!(request.map_profile().unwrap().value.ticks, 30);
        assert!(request.profile().is_err());
        assert_eq!(request.ares_setting(), None);
        let mut off = args.clone();
        off.extend(["--ares".into(), "off".into()]);
        let AppLaunchMode::TacticalCapture(request) = parse_launch_args(off.clone()).unwrap()
        else {
            panic!("wrong capture lifecycle");
        };
        assert_eq!(
            request.ares_setting(),
            Some(crate::util::ares_launch::AresSetting::Off)
        );
        off.extend(["--ares".into(), "On".into()]);
        assert!(parse_launch_args(off).is_err());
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
