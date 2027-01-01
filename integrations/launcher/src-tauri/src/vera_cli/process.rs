use crate::config::{app_data_dir, is_macos_app_bundle_exe, vera_data_dir};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

use super::settings::{game_directory, launch_settings};
use super::ipc_types::{GeneratedMapResult, ProbeReport};
use super::require_game_program;
use super::spawn_ini::{build_random_map_sed, GenerateMapRequest};

#[cfg(unix)]
use std::os::unix::process::CommandExt as UnixCommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const COMPLETED_EXITS: [i32; 5] = [0, 10, 11, 12, 13];
const KEPT_RUNS: usize = 5;
/// The online room file a relay launch stages beside `spawn.ini` and names in `[Relay] Room`
/// (VERA20k `docs/en/spawn.md`, "Online rooms").
pub const ROOM_FILE: &str = "room.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineRunningState {
    pub pid: u32,
    pub mode: String,
    pub label: String,
    pub run_dir: String,
    pub started_epoch_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineHandoffEvent {
    pub pid: u32,
    pub phase: String,
}

/// Returns true when VERA20k's `ra2.log` reports that initialization finished and its window is up.
pub fn log_indicates_window_ready(content: &str) -> bool {
    content.contains("Initialization complete")
        || content.contains("External launch: match on screen")
}

pub fn hide_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

pub fn restore_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Returns true only when `ra2.log` has been modified since `prev_sig` and is newer than `fresh_threshold`.
pub fn is_fresh_log_update(
    prev_sig: Option<(SystemTime, u64)>,
    cur_sig: Option<(SystemTime, u64)>,
    fresh_threshold: SystemTime,
) -> bool {
    match (prev_sig, cur_sig) {
        (Some(prev), Some(cur)) => cur != prev && cur.0 >= fresh_threshold,
        (None, Some(cur)) => cur.0 >= fresh_threshold,
        (_, None) => false,
    }
}

/// Snapshots `logs/ra2.log`'s `(mtime, byte_len)` before launching so the handoff watcher
/// only triggers on a fresh write from the newly spawned process.
pub fn snapshot_engine_log(work_dir: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(work_dir.join("logs").join("ra2.log")).ok()?;
    let mtime = meta.modified().ok()?;
    Some((mtime, meta.len()))
}

/// Watches VERA20k's startup log and hides the launcher window on the exact moment
/// VERA20k finishes initializing (or after a short fallback while still running).
/// Uses `exited_gate` so a hide can never race past an early exit/restore.
#[allow(clippy::too_many_arguments)]
pub fn start_handoff_watcher(
    app: AppHandle,
    running: RunningEngine,
    exited_gate: Arc<Mutex<bool>>,
    pid: u32,
    log_work_dir: PathBuf,
    launch_time: SystemTime,
    prev_log_sig: Option<(SystemTime, u64)>,
    hide_on_launch: bool,
) {
    let _ = app.emit(
        "engine-handoff",
        &EngineHandoffEvent {
            pid,
            phase: "starting".to_string(),
        },
    );

    if !hide_on_launch {
        let _ = app.emit(
            "engine-handoff",
            &EngineHandoffEvent {
                pid,
                phase: "visible".to_string(),
            },
        );
        return;
    }

    std::thread::spawn(move || {
        let log_path = log_work_dir.join("logs").join("ra2.log");
        let fresh_threshold = launch_time
            .checked_sub(Duration::from_millis(200))
            .unwrap_or(UNIX_EPOCH);

        for tick in 0..45 {
            std::thread::sleep(Duration::from_millis(100));

            if exited_gate.lock().map(|g| *g).unwrap_or(true) {
                return;
            }
            if running.current().map(|s| s.pid) != Some(pid) {
                return;
            }

            let cur_sig = fs::metadata(&log_path)
                .ok()
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            let log_updated = is_fresh_log_update(prev_log_sig, cur_sig, fresh_threshold);

            let ready = log_updated
                && fs::read_to_string(&log_path)
                    .map(|txt| log_indicates_window_ready(&txt))
                    .unwrap_or(false);

            // Hide immediately when ready, or after ~4.0s fallback if process is still alive
            if ready || tick >= 40 {
                if let Ok(exited) = exited_gate.lock() {
                    if *exited {
                        return;
                    }
                    hide_main_window(&app);
                    let _ = app.emit(
                        "engine-handoff",
                        &EngineHandoffEvent {
                            pid,
                            phase: "hidden".to_string(),
                        },
                    );
                }
                return;
            }
        }
    });
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineExitEvent {
    pub pid: u32,
    pub mode: String,
    pub label: String,
    pub exit_code: i32,
    pub result: String,
    pub reason: Option<String>,
    pub failure: Option<String>,
    pub rules_parts: Option<Value>,
    pub duration_seconds: f64,
    pub frames: u32,
    pub watch: bool,
    /// The player left the match for now, and can reconnect to it.
    pub can_return: bool,
    pub log_tail: Option<String>,
    pub run_dir: String,
}

#[derive(Debug, Clone, Default)]
enum RunningSlot {
    #[default]
    Idle,
    Starting(String),
    Running {
        state: EngineRunningState,
        stop_requested: bool,
    },
}

#[derive(Clone, Default)]
pub struct RunningEngine {
    inner: Arc<Mutex<RunningSlot>>,
}

impl RunningEngine {
    pub fn current(&self) -> Option<EngineRunningState> {
        self.inner.lock().ok().and_then(|g| match &*g {
            RunningSlot::Running { state, .. } => Some(state.clone()),
            _ => None,
        })
    }

    /// Whether a game is starting or running.
    pub fn busy(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|g| !matches!(*g, RunningSlot::Idle))
    }

    /// Atomically reserves the engine slot before any files are mutated or spawned.
    pub fn try_reserve(&self, label: &str) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Engine state lock poisoned".to_string())?;
        match &*guard {
            RunningSlot::Idle => {
                *guard = RunningSlot::Starting(label.to_string());
                Ok(())
            }
            RunningSlot::Starting(lbl) => Err(format!("VERA20k is already starting ({lbl})")),
            RunningSlot::Running { state, .. } => Err(format!(
                "VERA20k is already running (PID {}, {})",
                state.pid, state.label
            )),
        }
    }

    /// Promotes a reserved `Starting` slot into `Running` once spawned.
    pub fn activate(&self, state: EngineRunningState) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = RunningSlot::Running {
                state,
                stop_requested: false,
            };
        }
    }

    /// Releases a `Starting` reservation on staging or spawn error.
    pub fn cancel_reservation(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if matches!(*guard, RunningSlot::Starting(_)) {
                *guard = RunningSlot::Idle;
            }
        }
    }

    /// Marks the active run as intentionally stopped by the user and returns its PID.
    pub fn mark_stop_requested(&self) -> Option<u32> {
        let mut guard = self.inner.lock().ok()?;
        match &mut *guard {
            RunningSlot::Running {
                state,
                stop_requested,
            } => {
                *stop_requested = true;
                Some(state.pid)
            }
            _ => None,
        }
    }

    /// Releases the matching running PID and returns whether the user requested a stop.
    pub fn release_and_take_stopped(&self, pid: u32) -> bool {
        if let Ok(mut guard) = self.inner.lock() {
            if let RunningSlot::Running {
                state,
                stop_requested,
            } = &*guard
            {
                if state.pid == pid {
                    let stopped = *stop_requested;
                    *guard = RunningSlot::Idle;
                    return stopped;
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchResponse {
    pub pid: u32,
    pub run_dir: String,
    pub spawn_ini_path: String,
    pub command_preview: String,
    pub used_bundle_dir: bool,
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(super) fn new_headless_command(exe: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `vera20k --probe` against the configured game folder, mod, and optional map.
pub fn run_probe(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
) -> Result<ProbeReport, String> {
    run_probe_with_options(vera_bin, ra2_dir, mod_folder, map_file, None, None)
}

/// Runs `vera20k --probe` with an optional interface language tag (`--lang <tag>`).
/// Older `vera20k` binaries that do not understand `--lang` are retried once without it.
pub fn run_probe_with_lang(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
    lang: Option<&str>,
) -> Result<ProbeReport, String> {
    run_probe_with_options(vera_bin, ra2_dir, mod_folder, map_file, None, lang)
}

/// An online room for the probe to report on (VERA20k `docs/en/spawn.md`, "Online rooms"): its
/// room file, and the lobby that serves the room's official rules when neither the game folder
/// nor the game's `OfficialRules/` cache holds them.
pub struct ProbeRoom<'a> {
    pub file: &'a Path,
    pub service_url: &'a str,
}

/// `vera20k --probe`, with `--room` and `--service-url` for a room: the report then adds
/// `room`, the rules digest and official ruleset the game will tell that room.
pub fn run_probe_with_room(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
    room: Option<&ProbeRoom<'_>>,
) -> Result<ProbeReport, String> {
    run_probe_with_options(vera_bin, ra2_dir, mod_folder, map_file, room, None)
}

pub(super) fn is_unsupported_probe_lang_error(stderr: &str) -> bool {
    let low = stderr.to_ascii_lowercase();
    low.contains("unexpected probe argument") && low.contains("--lang")
}

pub(super) fn validate_probe_lang(lang: Option<&str>) -> Result<Option<&str>, String> {
    let Some(tag) = lang.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let bytes = tag.as_bytes();
    let valid = bytes.len() <= 32
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err(format!("Invalid language tag for vera20k --probe: {tag:?}"));
    }
    Ok(Some(tag))
}

// Use the same selection for probes, map generation, options and play.
pub(super) fn mod_args(folder: Option<&str>) -> Vec<&str> {
    match folder.map(str::trim).filter(|name| !name.is_empty()) {
        Some(crate::config::PROFILE_MODS) => Vec::new(),
        Some(name) => vec!["--mod", name],
        None => vec!["--no-mod"],
    }
}

fn run_probe_with_options(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
    room: Option<&ProbeRoom<'_>>,
    lang: Option<&str>,
) -> Result<ProbeReport, String> {
    require_game_program(vera_bin)?;

    let clean_lang = validate_probe_lang(lang)?;
    let run_once = |with_lang: Option<&str>| -> Result<(bool, String, String), String> {
        let mut cmd = super::options::probe_command(vera_bin);
        cmd.arg("--probe");
        if let Some(dir) = ra2_dir.filter(|s| !s.trim().is_empty()) {
            cmd.args(["--ra2-dir", dir]);
        }
        cmd.args(mod_args(mod_folder));
        if let Some(map) = map_file.filter(|s| !s.trim().is_empty()) {
            cmd.args(["--map", map]);
        }
        if let Some(tag) = with_lang {
            cmd.args(["--lang", tag]);
        }
        if let Some(room) = room {
            cmd.arg("--room").arg(room.file);
            cmd.args(["--service-url", room.service_url]);
        }

        let out = cmd
            .output()
            .map_err(|e| format!("Failed to run vera20k --probe: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        Ok((out.status.success(), stdout, stderr))
    };

    let (ok, stdout, stderr) = run_once(clean_lang)?;
    if !ok {
        if clean_lang.is_some() && is_unsupported_probe_lang_error(&stderr) {
            let (retry_ok, retry_stdout, retry_stderr) = run_once(None)?;
            if !retry_ok {
                return Err(format!("vera20k --probe failed: {}", retry_stderr.trim()));
            }
            return parse_json_line_as(&retry_stdout);
        }
        return Err(format!("vera20k --probe failed: {}", stderr.trim()));
    }

    parse_json_line_as(&stdout)
}

/// Runs `vera20k --generate-map` using either a `VR1-…` share code or structured options.
pub fn run_generate_map(req: &GenerateMapRequest) -> Result<GeneratedMapResult, String> {
    require_game_program(&req.vera_bin)?;
    if !Path::new(&req.ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {}", req.ra2_dir));
    }

    let work_dir = app_data_dir().join("runs").join("gen-map");
    fs::create_dir_all(&work_dir).map_err(|e| format!("Failed to create gen-map dir: {e}"))?;
    let out_dir = app_data_dir().join("generated-maps");
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Failed to create generated-maps dir: {e}"))?;

    let ts = now_unix_ms();
    let mut cmd = new_headless_command(&req.vera_bin);
    game_directory(&mut cmd, &req.vera_bin, &req.ra2_dir);
    cmd.current_dir(&work_dir);

    let out_filename: String;
    let out_map: PathBuf;

    if let Some(code) = req
        .share_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let safe: String = code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(36)
            .collect();
        out_filename = format!("random_{safe}_{ts}.map");
        out_map = out_dir.join(&out_filename);
        cmd.args([
            "--generate-map",
            "--code",
            code,
            "--output",
            &out_map.to_string_lossy(),
        ]);
        cmd.args(mod_args(req.mod_folder.as_deref()));
    } else if let Some(opts) = &req.options {
        let sed_path = work_dir.join(format!("req_{ts}.sed"));
        fs::write(&sed_path, build_random_map_sed(opts))
            .map_err(|e| format!("Failed to write .sed file: {e}"))?;
        out_filename = format!("random_s{}_{}p_{ts}.map", opts.seed.min(65535), opts.players.clamp(2, 120));
        out_map = out_dir.join(&out_filename);
        cmd.args([
            "--generate-map",
            "--sed",
            &sed_path.to_string_lossy(),
            "--output",
            &out_map.to_string_lossy(),
        ]);
        cmd.args(mod_args(req.mod_folder.as_deref()));
    } else {
        return Err("Provide either a VR1 share code or random map options.".to_string());
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run vera20k --generate-map: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("vera20k --generate-map failed: {}", stderr.trim()));
    }

    let mut report: GeneratedMapResult =
        parse_json_line_as(&String::from_utf8_lossy(&out.stdout))?;
    report.output_path = out_map.to_string_lossy().to_string();
    report.filename = out_filename;
    Ok(report)
}

fn write_private_file(path: &Path, body: &[u8]) -> Result<(), String> {
    fs::write(path, body).map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn prune_old_runs(runs_root: &Path, prefix: &str, keep: usize) {
    let Ok(entries) = fs::read_dir(runs_root) else {
        return;
    };
    let mut dirs: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = e.file_name();
            if p.is_dir() && name.to_string_lossy().starts_with(prefix) {
                let mtime = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                Some((p, mtime))
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by_key(|a| std::cmp::Reverse(a.1));
    for (old, _) in dirs.into_iter().skip(keep) {
        let _ = fs::remove_dir_all(old);
    }
}

fn read_latest_log_tail(work_dir: &Path, max_lines: usize) -> Option<String> {
    let logs_dir = work_dir.join("logs");
    let entries = fs::read_dir(&logs_dir).ok()?;
    let mut candidates: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.is_file()
                && p.extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("txt"))
            {
                let mtime = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                Some((p, mtime))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by_key(|a| std::cmp::Reverse(a.1));
    let (latest, _) = candidates.first()?;
    let content = fs::read_to_string(latest).ok()?;
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    Some(lines[start..].join("\n"))
}

/// Manages staging, spawning, waiting, cleanup, and `engine-started` / `engine-exited` events
/// for `-SPAWN` and direct launches.
#[allow(clippy::too_many_arguments)]
pub fn spawn_engine_managed(
    app: &AppHandle,
    running: &RunningEngine,
    vera_bin: &str,
    ra2_dir: &str,
    mod_folder: Option<&str>,
    spawn_ini_text: Option<&str>,
    map_path: Option<&str>,
    mode: &str,
    label: &str,
) -> Result<LaunchResponse, String> {
    spawn_engine_managed_with_room(
        app,
        running,
        vera_bin,
        ra2_dir,
        mod_folder,
        spawn_ini_text,
        map_path,
        None,
        mode,
        label,
        None,
    )
}

/// [`spawn_engine_managed`] for a relay launch in an online room: `room_json` is staged as
/// [`ROOM_FILE`] beside `spawn.ini`, whose `[Relay] Room` names it.
#[allow(clippy::too_many_arguments)]
pub fn spawn_engine_managed_with_room(
    app: &AppHandle,
    running: &RunningEngine,
    vera_bin: &str,
    ra2_dir: &str,
    mod_folder: Option<&str>,
    spawn_ini_text: Option<&str>,
    map_path: Option<&str>,
    room_json: Option<&str>,
    mode: &str,
    label: &str,
    player: Option<(&crate::lobby_v4::rejoin::PlayerLaunch, bool)>,
) -> Result<LaunchResponse, String> {
    let exe_path = Path::new(vera_bin);
    require_game_program(vera_bin)?;
    if !Path::new(ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {ra2_dir}"));
    }
    if let Some(mp) = map_path {
        if !Path::new(mp).is_file() {
            return Err(format!("Selected map file not found: {mp}"));
        }
    }

    // Reserve RunningEngine ATOMICALLY before touching any shared directory or config file.
    running.try_reserve(label)?;

    let launcher_cfg = crate::config::load_config();
    let use_bundle_dir = is_macos_app_bundle_exe(exe_path);

    let work_dir_res: Result<PathBuf, String> = if use_bundle_dir {
        (|| {
            let dir = vera_data_dir(Some(vera_bin));
            fs::create_dir_all(&dir)
                .map_err(|e| format!("Failed to create VERA20k data dir: {e}"))?;

            let _ = fs::remove_file(dir.join("spawn_result.json"));
            Ok(dir)
        })()
    } else {
        (|| {
            let runs_root = app_data_dir().join("runs");
            let dir = runs_root.join(format!("spawn-{}", now_unix_ms()));
            fs::create_dir_all(&dir).map_err(|e| format!("Failed to create run dir: {e}"))?;
            prune_old_runs(&runs_root, "spawn-", KEPT_RUNS);
            Ok(dir)
        })()
    };

    let work_dir = match work_dir_res {
        Ok(d) => d,
        Err(e) => {
            cleanup_staged_files(&vera_data_dir(Some(vera_bin)), false, false, use_bundle_dir);
            running.cancel_reservation();
            return Err(e);
        }
    };

    let spawn_ini_path = work_dir.join("spawn.ini");
    let staged_map_path = work_dir.join("spawnmap.ini");

    let mut staged_spawn = false;
    let mut staged_map = false;

    let stage_result: Result<(), String> = (|| {
        if let Some(ini) = spawn_ini_text {
            write_private_file(&spawn_ini_path, ini.as_bytes())?;
            staged_spawn = true;
            if let Some(room) = room_json {
                write_private_file(&work_dir.join(ROOM_FILE), room.as_bytes())?;
            }
        }
        if let Some(mp) = map_path {
            let bytes =
                fs::read(mp).map_err(|e| format!("Failed to read map file {mp}: {e}"))?;
            write_private_file(&staged_map_path, &bytes)?;
            staged_map = true;
        }
        Ok(())
    })();

    if let Err(err) = stage_result {
        cleanup_staged_files(&work_dir, staged_spawn, staged_map, use_bundle_dir);
        running.cancel_reservation();
        return Err(err);
    }

    let mut cmd = Command::new(vera_bin);
    let rejoin_dir = crate::lobby_v4::rejoin::directory();
    let match_id = player.and_then(|(launch, fresh)| {
        if fresh && launch.save(&rejoin_dir).is_err() {
            // An unwritable profile must not stop the room starting.
            return None;
        }
        cmd.env(vera20k_util::util::match_rejoin::DIRECTORY_ENV, &rejoin_dir);
        launch.start["match_id"].as_str().map(str::to_owned)
    });
    game_directory(&mut cmd, vera_bin, ra2_dir);
    launch_settings(&mut cmd, &launcher_cfg.player_name, &launcher_cfg.engine_settings);
    cmd.current_dir(&work_dir);
    let mut preview_parts = vec![format!("\"{vera_bin}\"")];
    let selection = mod_args(mod_folder);
    cmd.args(&selection);
    match selection.as_slice() {
        ["--mod", name] => preview_parts.push(format!("--mod \"{name}\"")),
        ["--no-mod"] => preview_parts.push("--no-mod".into()),
        _ => {}
    }
    if spawn_ini_text.is_some() {
        cmd.arg("-SPAWN");
        preview_parts.push("-SPAWN".to_string());
    }
    let command_preview = preview_parts.join(" ");

    let prev_log_sig = snapshot_engine_log(&work_dir);
    let launch_time = SystemTime::now();
    let hide_on_launch = launcher_cfg.hide_on_launch;
    let exited_gate = Arc::new(Mutex::new(false));

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let (Some(id), Some((_, true))) = (&match_id, player) {
                vera20k_util::util::match_rejoin::forget(&rejoin_dir, id);
            }
            cleanup_staged_files(&work_dir, staged_spawn, staged_map, use_bundle_dir);
            running.cancel_reservation();
            return Err(format!("Failed to launch VERA20k: {e}"));
        }
    };

    let pid = child.id();
    let run_dir_str = work_dir.to_string_lossy().to_string();
    let started_state = EngineRunningState {
        pid,
        mode: mode.to_string(),
        label: label.to_string(),
        run_dir: run_dir_str.clone(),
        started_epoch_ms: now_unix_ms(),
    };

    running.activate(started_state.clone());

    let _ = app.emit("engine-started", &started_state);
    start_handoff_watcher(
        app.clone(),
        running.clone(),
        exited_gate.clone(),
        pid,
        work_dir.clone(),
        launch_time,
        prev_log_sig,
        hide_on_launch,
    );

    let launched = player.map(|(launch, fresh)| (launch.clone(), fresh));
    let app_clone = app.clone();
    let running_clone = running.clone();
    let mode_owned = mode.to_string();
    let label_owned = label.to_string();
    let work_dir_clone = work_dir.clone();
    let spawn_ini_owned = spawn_ini_text.map(String::from);

    std::thread::spawn(move || {
        let status = child.wait().ok();
        let exit_code = status.as_ref().and_then(|s| s.code()).unwrap_or(1);

        let was_stopped = running_clone.release_and_take_stopped(pid);
        let report_bytes = fs::read(work_dir_clone.join("spawn_result.json")).ok();
        let report: Option<Value> = report_bytes
            .as_deref()
            .and_then(|bytes| serde_json::from_slice(bytes).ok());

        let result_str = if was_stopped {
            "cancelled".to_string()
        } else {
            report
                .as_ref()
                .and_then(|r| r.get("result"))
                .and_then(|v| v.as_str())
                .map(String::from)
                .unwrap_or_else(|| match exit_code {
                    0 => "quit".to_string(),
                    10 => "won".to_string(),
                    11 => "lost".to_string(),
                    12 => "draw".to_string(),
                    13 => "disconnected".to_string(),
                    _ => "failed".to_string(),
                })
        };

        let can_return = !was_stopped
            && report
                .as_ref()
                .and_then(|r| r.get("can_return"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if match_is_over(&result_str, exit_code, can_return) {
            if let Some(id) = &match_id {
                vera20k_util::util::match_rejoin::forget(&rejoin_dir, id);
            }
        } else if let (Some((launch, fresh)), false) = (launched, can_return) {
            if let Some(lobby) = app_clone.try_state::<crate::lobby_v4::LobbyManager>() {
                lobby.game_lost(launch, fresh);
            }
        }
        let reason = if was_stopped {
            None
        } else {
            report
                .as_ref()
                .and_then(|r| r.get("reason"))
                .and_then(|v| v.as_str())
                .map(String::from)
        };
        let failure = if was_stopped {
            None
        } else {
            report
                .as_ref()
                .and_then(|r| r.get("failure"))
                .and_then(|v| v.as_str())
                .map(String::from)
        };
        let rules_parts = if was_stopped {
            None
        } else {
            report
                .as_ref()
                .and_then(|r| r.get("rules_parts"))
                .cloned()
                .filter(|v| v.is_object())
        };
        let duration_seconds = report
            .as_ref()
            .and_then(|r| r.get("duration_seconds"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let frames = report
            .as_ref()
            .and_then(|r| r.get("frames"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let watch = report
            .as_ref()
            .and_then(|r| r.get("watch"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let is_failure =
            !was_stopped && (result_str == "failed" || !COMPLETED_EXITS.contains(&exit_code));
        if mode_owned == "online" && !watch {
            if let Some(counts) = app_clone.try_state::<crate::launcher_counts::Counts>() {
                counts.online_exit(was_stopped, is_failure, result_str == "disconnected", status);
            }
        }
        let log_tail = if is_failure {
            crate::diagnostics::save_failure_snapshot(
                pid,
                spawn_ini_owned.as_deref(),
                report_bytes.as_deref(),
            );
            read_latest_log_tail(&work_dir_clone, 40)
        } else {
            None
        };

        cleanup_staged_files(
            &work_dir_clone,
            staged_spawn,
            staged_map,
            use_bundle_dir,
        );
        if let Ok(mut exited) = exited_gate.lock() {
            *exited = true;
            restore_main_window(&app_clone);
        }

        let event = EngineExitEvent {
            pid,
            mode: mode_owned,
            label: label_owned,
            exit_code,
            result: result_str,
            reason,
            failure,
            rules_parts,
            duration_seconds,
            frames,
            watch,
            can_return,
            log_tail,
            run_dir: work_dir_clone.to_string_lossy().to_string(),
        };
        let _ = app_clone.emit("engine-exited", &event);
    });

    Ok(LaunchResponse {
        pid,
        run_dir: run_dir_str,
        spawn_ini_path: if staged_spawn {
            spawn_ini_path.to_string_lossy().to_string()
        } else {
            String::new()
        },
        command_preview,
        used_bundle_dir: use_bundle_dir,
    })
}

pub fn direct_launch_work_dir(vera_bin: &str) -> PathBuf {
    vera_data_dir(Some(vera_bin))
}

pub fn read_text_file_tail(path: &Path, max_lines: usize) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = content
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(max_lines);
    Some(lines[start..].join("\n"))
}

fn open_direct_stderr_capture() -> Option<(PathBuf, fs::File)> {
    let logs_dir = app_data_dir().join("logs");
    fs::create_dir_all(&logs_dir).ok()?;
    if let Ok(entries) = fs::read_dir(&logs_dir) {
        let mut stale: Vec<(SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("direct-stderr-") && name.ends_with(".log") {
                    let mtime = e.metadata().ok()?.modified().unwrap_or(UNIX_EPOCH);
                    Some((mtime, e.path()))
                } else {
                    None
                }
            })
            .collect();
        stale.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
        for (_, path) in stale.into_iter().skip(4) {
            let _ = fs::remove_file(path);
        }
    }
    let path = logs_dir.join(format!("direct-stderr-{}.log", now_unix_ms()));
    let file = fs::File::create(&path).ok()?;
    Some((path, file))
}

/// Launches VERA20k directly into its original in-game menu and exits the launcher cleanly
/// once the game window is up (or stays open and reports an error if startup fails early).
pub fn spawn_engine_direct_and_exit(
    app: &AppHandle,
    running: &RunningEngine,
    vera_bin: &str,
    ra2_dir: &str,
    mod_folder: Option<&str>,
    label: &str,
) -> Result<LaunchResponse, String> {
    let exe_path = Path::new(vera_bin);
    require_game_program(vera_bin)?;
    if !Path::new(ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {ra2_dir}"));
    }

    running.try_reserve(label)?;

    let launcher_cfg = crate::config::load_config();
    let use_bundle_dir = is_macos_app_bundle_exe(exe_path);

    // Direct menu launches stage no spawn files and must use the persistent engine data folder
    // so saves, replays, and logs stay intact across runs on every platform.
    let work_dir = direct_launch_work_dir(vera_bin);
    if let Err(e) = fs::create_dir_all(&work_dir) {
        running.cancel_reservation();
        return Err(format!("Failed to create VERA20k data dir: {e}"));
    }
    let _ = fs::remove_file(work_dir.join("spawn_result.json"));

    let mut cmd = Command::new(vera_bin);
    game_directory(&mut cmd, vera_bin, ra2_dir);
    launch_settings(
        &mut cmd,
        &launcher_cfg.player_name,
        &launcher_cfg.engine_settings,
    );
    cmd.current_dir(&work_dir);
    #[cfg(unix)]
    cmd.process_group(0);

    let stderr_capture = open_direct_stderr_capture();
    let stderr_path = stderr_capture.as_ref().map(|(p, _)| p.clone());
    cmd.stdin(Stdio::null()).stdout(Stdio::null());
    if let Some((_, file)) = stderr_capture {
        cmd.stderr(Stdio::from(file));
    } else {
        cmd.stderr(Stdio::null());
    }

    let mut preview_parts = vec![format!("\"{vera_bin}\"")];
    let selection = mod_args(mod_folder);
    cmd.args(&selection);
    match selection.as_slice() {
        ["--mod", name] => preview_parts.push(format!("--mod \"{name}\"")),
        ["--no-mod"] => preview_parts.push("--no-mod".into()),
        _ => {}
    }
    let command_preview = preview_parts.join(" ");

    let prev_log_sig = snapshot_engine_log(&work_dir);
    let launch_time = SystemTime::now();

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(ref p) = stderr_path {
                let _ = fs::remove_file(p);
            }
            running.cancel_reservation();
            return Err(format!("Failed to launch VERA20k: {e}"));
        }
    };

    let pid = child.id();
    let run_dir_str = work_dir.to_string_lossy().to_string();
    let started_state = EngineRunningState {
        pid,
        mode: "direct".to_string(),
        label: label.to_string(),
        run_dir: run_dir_str.clone(),
        started_epoch_ms: now_unix_ms(),
    };
    running.activate(started_state.clone());
    let _ = app.emit("engine-started", &started_state);

    let app_clone = app.clone();
    let running_clone = running.clone();
    let work_dir_clone = work_dir.clone();
    let label_owned = label.to_string();

    std::thread::spawn(move || {
        let log_path = work_dir_clone.join("logs").join("ra2.log");
        let fresh_threshold = launch_time
            .checked_sub(Duration::from_millis(200))
            .unwrap_or(UNIX_EPOCH);

        let emit_exit = |status: Option<std::process::ExitStatus>| {
            let exit_code = status.and_then(|s| s.code()).unwrap_or(1);
            let was_stopped = running_clone.release_and_take_stopped(pid);
            let result_str = if was_stopped {
                "cancelled".to_string()
            } else if exit_code == 0 {
                "quit".to_string()
            } else {
                "failed".to_string()
            };
            let log_tail = if !was_stopped && exit_code != 0 {
                stderr_path
                    .as_deref()
                    .and_then(|p| read_text_file_tail(p, 20))
                    .or_else(|| read_latest_log_tail(&work_dir_clone, 40))
            } else {
                None
            };
            if let Some(ref p) = stderr_path {
                let _ = fs::remove_file(p);
            }
            restore_main_window(&app_clone);
            let _ = app_clone.emit(
                "engine-exited",
                &EngineExitEvent {
                    pid,
                    mode: "direct".to_string(),
                    label: label_owned.clone(),
                    exit_code,
                    result: result_str,
                    reason: None,
                    failure: None,
                    rules_parts: None,
                    duration_seconds: 0.0,
                    frames: 0,
                    watch: false,
                    can_return: false,
                    log_tail,
                    run_dir: work_dir_clone.to_string_lossy().to_string(),
                },
            );
        };

        const HANDOFF_TICKS: u32 = 50;
        for tick in 0..HANDOFF_TICKS {
            std::thread::sleep(Duration::from_millis(80));
            if let Ok(Some(status)) = child.try_wait() {
                emit_exit(Some(status));
                return;
            }

            // If the user switched into the full launcher (e.g., via deep link), stay alive
            // and track the running engine normally instead of exiting.
            if app_clone
                .try_state::<crate::LauncherWindowMode>()
                .is_some_and(|m| m.is_full())
            {
                let status = child.wait().ok();
                emit_exit(status);
                return;
            }

            let cur_sig = fs::metadata(&log_path)
                .ok()
                .and_then(|m| Some((m.modified().ok()?, m.len())));
            let log_updated = is_fresh_log_update(prev_log_sig, cur_sig, fresh_threshold);
            let ready = log_updated
                && fs::read_to_string(&log_path)
                    .map(|txt| log_indicates_window_ready(&txt))
                    .unwrap_or(false);

            // Once VERA20k is up (or after ~4.0s fallback while still running), hand off and exit.
            if ready || tick + 1 == HANDOFF_TICKS {
                if app_clone
                    .try_state::<crate::LauncherWindowMode>()
                    .is_some_and(|m| m.is_full())
                {
                    let status = child.wait().ok();
                    emit_exit(status);
                    return;
                }
                hide_main_window(&app_clone);
                let _ = app_clone.emit(
                    "engine-handoff",
                    &EngineHandoffEvent {
                        pid,
                        phase: "hidden".to_string(),
                    },
                );
                std::thread::sleep(Duration::from_millis(120));
                app_clone.exit(0);
                return;
            }
        }
    });

    Ok(LaunchResponse {
        pid,
        run_dir: run_dir_str,
        spawn_ini_path: String::new(),
        command_preview,
        used_bundle_dir: use_bundle_dir,
    })
}

/// Whether a game that closed with this result leaves its player no match to
/// reconnect to.
pub(super) fn match_is_over(result: &str, exit_code: i32, can_return: bool) -> bool {
    !can_return
        && (matches!(result, "won" | "lost" | "draw") || (result == "quit" && exit_code == 0))
}

fn cleanup_staged_files(
    work_dir: &Path,
    staged_spawn: bool,
    staged_map: bool,
    use_bundle_dir: bool,
) {
    if staged_spawn {
        let _ = fs::remove_file(work_dir.join("spawn.ini"));
        let _ = fs::remove_file(work_dir.join(ROOM_FILE));
    }
    if staged_map && use_bundle_dir {
        let _ = fs::remove_file(work_dir.join("spawnmap.ini"));
    }

}

/// Terminates the currently running VERA20k child process, if any.
pub fn stop_running_process(running: &RunningEngine) -> Result<bool, String> {
    let Some(pid) = running.mark_stop_requested() else {
        return Ok(false);
    };
    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map_err(|e| format!("Failed to signal process {pid}: {e}"))?;
        Ok(status.success())
    }
    #[cfg(windows)]
    {
        let status = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to terminate process {pid}: {e}"))?;
        Ok(status.success())
    }
}

pub fn parse_json_line_as<T: DeserializeOwned>(stdout: &str) -> Result<T, String> {
    let val = parse_json_line(stdout)?;
    serde_json::from_value(val)
        .map_err(|e| format!("Unexpected JSON schema in vera20k output: {e}"))
}

pub fn parse_json_line(stdout: &str) -> Result<Value, String> {
    for line in stdout.lines().rev() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                return Ok(val);
            }
        }
    }
    Err(format!(
        "No valid JSON payload found in vera20k output: {}",
        stdout.trim()
    ))
}
