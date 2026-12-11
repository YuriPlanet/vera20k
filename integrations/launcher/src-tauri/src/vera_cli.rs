use crate::config::{
    app_data_dir, clamp_input_delay_ticks, is_macos_app_bundle_exe, vera_data_dir, EngineSettings,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const COMPLETED_EXITS: [i32; 5] = [0, 10, 11, 12, 13];
const KEPT_RUNS: usize = 5;
const BUNDLE_CONFIG_BAK: &str = "config.toml.launcher-bak";
/// The online room file a relay launch stages beside `spawn.ini` and names in `[Relay] Room`
/// (VERA20k `docs/en/spawn.md`, "Online rooms").
pub const ROOM_FILE: &str = "room.json";

fn default_ai_handicap() -> u32 {
    1
}

fn default_game_mode() -> i32 {
    1
}

fn default_true() -> bool {
    true
}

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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkirmishSeat {
    pub name: String,
    pub is_ai: bool,
    /// `-1` means Random (resolved by the launcher before writing `spawn.ini`);
    /// `>= 0` is a concrete country index from `vera20k --probe`.
    pub side_index: i32,
    pub color_index: u32,
    pub team: i32,
    pub start: u32,
    /// `0` = Brutal, `1` = Medium, `2` = Easy.
    #[serde(default = "default_ai_handicap")]
    pub ai_difficulty: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkirmishLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    /// Absolute path to the `.map`/`.mpr`/`.yrm` file staged beside `spawn.ini` as `spawnmap.ini`.
    pub map_path: String,
    #[serde(default)]
    pub scenario: String,
    pub player_name: String,
    #[serde(default = "default_game_mode")]
    pub game_mode: i32,
    pub game_speed: u32,
    pub credits: u32,
    pub unit_count: u32,
    pub tech_level: u32,
    pub short_game: bool,
    pub superweapons: bool,
    pub mcv_repacks: bool,
    pub bases: bool,
    #[serde(default)]
    pub crates: bool,
    #[serde(default = "default_true")]
    pub bridge_destroy: bool,
    #[serde(default)]
    pub build_off_ally: bool,
    #[serde(default)]
    pub fog_of_war: bool,
    #[serde(default)]
    pub multi_engineer: bool,
    #[serde(default)]
    pub harvester_truce: bool,
    #[serde(default = "default_true")]
    pub allies_allowed: bool,
    pub mod_folder: Option<String>,
    #[serde(default)]
    pub selectable_country_indices: Vec<u32>,
    #[serde(default)]
    pub expected_version: Option<String>,
    #[serde(default)]
    pub expected_rules_digest: Option<String>,
    #[serde(default)]
    pub expected_map_digest: Option<String>,
    pub seats: Vec<SkirmishSeat>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    pub scenario: String,
    pub difficulty: u32,
    #[serde(default)]
    pub game_speed: Option<u32>,
    pub mod_folder: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawSpawnLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    pub mod_folder: Option<String>,
    pub spawn_ini: String,
    pub map_path: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomMapOptions {
    pub seed: u32,
    pub players: u32,
    /// `0..=3` Small..Very Large, `4..=7` Huge..Colossal.
    pub size: u32,
    /// `0` archipelago, `1` continent, `2` team continent, `3` inland, `4` mountainous.
    pub map_type: u32,
    /// `0` temperate, `1` snow (headless `--generate-map` currently accepts 0..=1).
    pub theater: u32,
    #[serde(default = "default_true")]
    pub fair_starts: bool,
    /// `0` morning, `1` afternoon, `2` dusk, `3` night.
    #[serde(default)]
    pub time: Option<u32>,
    /// `0` low, `1` moderate, `2` high, `3` extreme.
    #[serde(default)]
    pub resources: Option<u32>,
    #[serde(default)]
    pub water_amount: Option<u32>,
    #[serde(default)]
    pub ruggedness: Option<u32>,
    #[serde(default)]
    pub vegetation: Option<u32>,
    #[serde(default)]
    pub tiberium: Option<u32>,
    #[serde(default)]
    pub region_size: Option<u32>,
    #[serde(default)]
    pub accessibility: Option<u32>,
    #[serde(default)]
    pub tech_buildings: Option<u32>,
    #[serde(default)]
    pub derelicts: Option<u32>,
    #[serde(default)]
    pub damage: Option<u32>,
    #[serde(default)]
    pub civilians: Option<u32>,
    #[serde(default)]
    pub animals: Option<u32>,
    #[serde(default)]
    pub wild: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateMapRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    #[serde(default)]
    pub mod_folder: Option<String>,
    #[serde(default)]
    pub share_code: Option<String>,
    #[serde(default)]
    pub options: Option<RandomMapOptions>,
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

fn new_headless_command(exe: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Escape a path or string for inclusion inside a TOML basic string ("...").
pub fn escape_toml_string(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Build a valid `config.toml` with the mandatory `[paths]` header directing VERA20k
/// to the user's retail RA2/YR directory and optional mod folder.
pub fn build_config_toml(ra2_dir: &str, mod_folder: Option<&str>) -> String {
    let mut out = format!("[paths]\nra2_dir = \"{}\"\n", escape_toml_string(ra2_dir));
    if let Some(m) = mod_folder.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("mod = \"{}\"\n", escape_toml_string(m.trim())));
    }
    out
}

/// Build a full VERA20k `config.toml` including `[paths]`, `[graphics]`, `[gameplay]`, and `[profile]`.
pub fn build_config_toml_with_settings(
    ra2_dir: &str,
    mod_folder: Option<&str>,
    player_name: Option<&str>,
    settings: &EngineSettings,
) -> String {
    let mut out = build_config_toml(ra2_dir, mod_folder);
    let delay = clamp_input_delay_ticks(settings.input_delay_ticks);
    out.push_str(&format!(
        "\n[graphics]\nextra_animations = {}\ntranslucent_fog = {}\nhigh_terrain_building_lift = {}\n",
        settings.extra_animations, settings.translucent_fog, settings.high_terrain_building_lift
    ));
    out.push_str(&format!(
        "\n[gameplay]\ninput_delay_ticks = {delay}\npause_on_focus_loss = {}\n",
        settings.pause_on_focus_loss
    ));
    if let Some(name) = player_name.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("\n[profile]\nname = \"{}\"\n", escape_toml_string(name)));
    }
    out
}

/// Simple deterministic-per-seed xorshift64 to resolve Random factions without extra dependencies.
fn pick_country_index(pool: &[u32], seed_base: u64, slot: usize) -> u32 {
    if pool.is_empty() {
        return 0;
    }
    let mut x = seed_base
        .wrapping_add((slot as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ 0xD1B5_4A32_D192_ED03;
    if x == 0 {
        x = 0x1234_5678_9ABC_DEF0;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    pool[(x as usize) % pool.len()]
}

fn resolve_country(raw: i32, pool: &[u32], seed_base: u64, slot: usize) -> u32 {
    if raw < 0 {
        pick_country_index(pool, seed_base, slot)
    } else {
        raw as u32
    }
}

/// Build a VERA20k-compatible `spawn.ini` for offline skirmish launches.
///
/// Validates seat count and team balance, resolves `Random` (`-1`) countries to concrete
/// indices, and always emits `Scenario=spawnmap.ini` and `SpecialHouseIsAlly=No`.
pub fn build_skirmish_spawn_ini(req: &SkirmishLaunchRequest) -> Result<String, String> {
    build_skirmish_spawn_ini_with_seed(req, now_unix_ms() ^ (std::process::id() as u64))
}

pub fn build_skirmish_spawn_ini_with_seed(
    req: &SkirmishLaunchRequest,
    random_seed: u64,
) -> Result<String, String> {
    let human = req
        .seats
        .iter()
        .find(|s| !s.is_ai)
        .cloned()
        .ok_or_else(|| "Skirmish requires at least one human player seat.".to_string())?;
    let ai_seats: Vec<&SkirmishSeat> = req.seats.iter().filter(|s| s.is_ai).collect();
    if ai_seats.is_empty() {
        return Err("Skirmish requires at least one AI opponent.".to_string());
    }
    if 1 + ai_seats.len() > 120 {
        return Err("Offline skirmish supports at most 120 total houses (1 human + 119 AI).".to_string());
    }

    // Check not all houses share the same team when the game mode admits teams (not FFA mode 2).
    if req.game_mode != 2 {
        let mut teams: Vec<i32> = Vec::with_capacity(1 + ai_seats.len());
        teams.push(human.team);
        for ai in &ai_seats {
            teams.push(ai.team);
        }
        if let Some(&first) = teams.first() {
            if first >= 0 && teams.iter().all(|&t| t == first) {
                return Err(
                    "All players and AI cannot be assigned to the same team.".to_string(),
                );
            }
        }
    }

    let default_pool: [u32; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    let country_pool: &[u32] = if req.selectable_country_indices.is_empty() {
        &default_pool
    } else {
        &req.selectable_country_indices
    };

    let human_side = resolve_country(human.side_index, country_pool, random_seed, 0);
    let human_name = if human.name.trim().is_empty() {
        req.player_name.trim()
    } else {
        human.name.trim()
    };
    let human_name = if human_name.is_empty() {
        "Commander"
    } else {
        human_name
    };

    let mut lines: Vec<String> = Vec::new();
    lines.push("[Settings]".to_string());
    lines.push("Scenario=spawnmap.ini".to_string());
    lines.push("SpecialHouseIsAlly=No".to_string());
    lines.push(format!("Name={human_name}"));
    lines.push(format!("Side={human_side}"));
    lines.push(format!("Color={}", human.color_index));
    lines.push(format!("GameMode={}", req.game_mode));
    lines.push(format!("GameSpeed={}", req.game_speed));
    lines.push(format!("Credits={}", req.credits));
    lines.push(format!("UnitCount={}", req.unit_count));
    lines.push(format!("TechLevel={}", req.tech_level));
    lines.push(format!("ShortGame={}", bool_ini(req.short_game)));
    lines.push(format!("Superweapons={}", bool_ini(req.superweapons)));
    lines.push(format!("MCVRedeploy={}", bool_ini(req.mcv_repacks)));
    lines.push(format!("Bases={}", bool_ini(req.bases)));
    lines.push(format!("Crates={}", bool_ini(req.crates)));
    lines.push(format!("BridgeDestroy={}", bool_ini(req.bridge_destroy)));
    lines.push(format!("BuildOffAlly={}", bool_ini(req.build_off_ally)));
    lines.push(format!("FogOfWar={}", bool_ini(req.fog_of_war)));
    lines.push(format!("MultiEngineer={}", bool_ini(req.multi_engineer)));
    lines.push(format!("HarvesterTruce={}", bool_ini(req.harvester_truce)));
    lines.push(format!("AlliesAllowed={}", bool_ini(req.allies_allowed)));
    lines.push("PlayerCount=1".to_string());
    lines.push(format!("AIPlayers={}", ai_seats.len()));
    if let Some(v) = req.expected_version.as_deref().filter(|s| !s.trim().is_empty()) {
        lines.push(format!("ExpectedVersion={}", v.trim()));
    }
    if let Some(d) = req
        .expected_rules_digest
        .as_deref()
        .filter(|s| s.trim().len() == 64)
    {
        lines.push(format!("ExpectedRulesDigest={}", d.trim()));
    }
    if let Some(d) = req
        .expected_map_digest
        .as_deref()
        .filter(|s| s.trim().len() == 64)
    {
        lines.push(format!("ExpectedMapDigest={}", d.trim()));
    }
    lines.push(String::new());

    lines.push("[HouseCountries]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        let side = resolve_country(ai.side_index, country_pool, random_seed, idx + 1);
        lines.push(format!("Multi{}={side}", idx + 2));
    }
    lines.push(String::new());

    lines.push("[HouseColors]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        lines.push(format!("Multi{}={}", idx + 2, ai.color_index));
    }
    lines.push(String::new());

    lines.push("[HouseHandicaps]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        // 0 = Brutal, 1 = Medium, 2 = Easy in YR spawn.ini
        lines.push(format!("Multi{}={}", idx + 2, ai.ai_difficulty.min(2)));
    }
    lines.push(String::new());

    // Explicit spawn locations (0-indexed in spawn.ini; 1-based in UI -> subtract 1 when > 0).
    // Deduplicate AI starts: VERA20k offline `-SPAWN` rejects duplicate explicit AI waypoints,
    // whereas omitting duplicates lets Gather synthesize extra starts automatically on any map.
    let mut spawn_lines: Vec<String> = Vec::new();
    let mut used_spawns: std::collections::HashSet<u32> = std::collections::HashSet::new();
    if human.start > 0 {
        used_spawns.insert(human.start);
        spawn_lines.push(format!("Multi1={}", human.start - 1));
    }
    for (idx, ai) in ai_seats.iter().enumerate() {
        if ai.start > 0 && used_spawns.insert(ai.start) {
            spawn_lines.push(format!("Multi{}={}", idx + 2, ai.start - 1));
        }
    }
    if !spawn_lines.is_empty() {
        lines.push("[SpawnLocations]".to_string());
        lines.extend(spawn_lines);
        lines.push(String::new());
    }

    // Pre-game teams are independent of mid-game AlliesAllowed; omit only in Free-for-All (GameMode=2).
    if req.game_mode != 2 {
        let mut team_lines: Vec<String> = Vec::new();
        if human.team >= 0 {
            team_lines.push(format!("Multi1={}", human.team));
        }
        for (idx, ai) in ai_seats.iter().enumerate() {
            if ai.team >= 0 {
                team_lines.push(format!("Multi{}={}", idx + 2, ai.team));
            }
        }
        if !team_lines.is_empty() {
            lines.push("[HouseTeams]".to_string());
            lines.extend(team_lines);
            lines.push(String::new());
        }
    }

    Ok(lines.join("\n"))
}

/// Build a single-player Campaign `spawn.ini` per VERA20k's external launch contract.
pub fn build_campaign_spawn_ini(req: &CampaignLaunchRequest) -> String {
    let diff = req.difficulty.min(2);
    let mut out = format!(
        "[Settings]\nScenario={}\nIsSinglePlayer=Yes\nDifficultyModeHuman={}\nDifficultyModeComputer={}\n",
        req.scenario.trim(),
        diff,
        2u32.saturating_sub(diff)
    );
    if let Some(speed) = req.game_speed {
        out.push_str(&format!("GameSpeed={}\n", speed.min(6)));
    }
    out
}

fn bool_ini(v: bool) -> &'static str {
    if v {
        "Yes"
    } else {
        "No"
    }
}

fn upsert_toml_section_keys(existing: &str, section: &str, updates: &[(&str, String)]) -> String {
    if updates.is_empty() {
        return existing.to_string();
    }
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_target = false;
    let mut seen_section = false;
    let mut written: Vec<bool> = vec![false; updates.len()];

    for line in existing.lines() {
        let trimmed = line.trim();
        let header_candidate = trimmed
            .split_once('#')
            .map(|(head, _)| head.trim())
            .unwrap_or(trimmed);
        if header_candidate.starts_with('[') && header_candidate.ends_with(']') {
            if in_target {
                for (idx, (key, val)) in updates.iter().enumerate() {
                    if !written[idx] {
                        out_lines.push(format!("{key} = {val}"));
                        written[idx] = true;
                    }
                }
            }
            let sec = header_candidate[1..header_candidate.len() - 1].trim();
            in_target = sec == section;
            if in_target {
                seen_section = true;
            }
            out_lines.push(line.to_string());
            continue;
        }
        if in_target && !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key_trimmed = k.trim();
                if let Some(idx) = updates.iter().position(|(uk, _)| *uk == key_trimmed) {
                    if !written[idx] {
                        out_lines.push(format!("{} = {}", updates[idx].0, updates[idx].1));
                        written[idx] = true;
                    }
                    continue;
                }
            }
        }
        out_lines.push(line.to_string());
    }

    if in_target {
        for (idx, (key, val)) in updates.iter().enumerate() {
            if !written[idx] {
                out_lines.push(format!("{key} = {val}"));
                written[idx] = true;
            }
        }
    }

    if !seen_section {
        if !out_lines.is_empty() && !out_lines.last().is_some_and(|l| l.is_empty()) {
            out_lines.push(String::new());
        }
        out_lines.push(format!("[{section}]"));
        for (key, val) in updates {
            out_lines.push(format!("{key} = {val}"));
        }
    }

    let mut result = out_lines.join("\n");
    result.push('\n');
    result
}

/// Non-destructively updates only `ra2_dir` inside `[paths]` of an existing `config.toml`,
/// preserving all other sections (`[graphics]`, `[gameplay]`, `[ini]`, `[profile]`) and comments.
pub fn patch_config_toml_ra2_dir(existing: &str, ra2_dir: &str) -> String {
    let val = format!("\"{}\"", escape_toml_string(ra2_dir));
    upsert_toml_section_keys(existing, "paths", &[("ra2_dir", val)])
}

/// Non-destructively updates `ra2_dir`, `[graphics]`, `[gameplay]`, and `[profile] name`
/// while preserving comments and unrelated sections such as `[ini]`.
pub fn patch_config_toml_with_settings(
    existing: &str,
    ra2_dir: &str,
    player_name: Option<&str>,
    settings: &EngineSettings,
) -> String {
    let delay = clamp_input_delay_ticks(settings.input_delay_ticks);
    let mut out = patch_config_toml_ra2_dir(existing, ra2_dir);
    out = upsert_toml_section_keys(
        &out,
        "graphics",
        &[
            ("extra_animations", settings.extra_animations.to_string()),
            ("translucent_fog", settings.translucent_fog.to_string()),
            (
                "high_terrain_building_lift",
                settings.high_terrain_building_lift.to_string(),
            ),
        ],
    );
    out = upsert_toml_section_keys(
        &out,
        "gameplay",
        &[
            ("input_delay_ticks", delay.to_string()),
            (
                "pause_on_focus_loss",
                settings.pause_on_focus_loss.to_string(),
            ),
        ],
    );
    if let Some(name) = player_name.map(str::trim).filter(|s| !s.is_empty()) {
        out = upsert_toml_section_keys(
            &out,
            "profile",
            &[("name", format!("\"{}\"", escape_toml_string(name)))],
        );
    }
    out
}

/// Restores an orphaned `config.toml.launcher-bak` inside `dir` and cleans staged spawn files.
pub fn recover_orphaned_bundle_config_in_dir(dir: &Path) {
    let bak = dir.join(BUNDLE_CONFIG_BAK);
    if bak.is_file() {
        let cfg = dir.join("config.toml");
        if let Ok(bytes) = fs::read(&bak) {
            if fs::write(&cfg, bytes).is_ok() {
                let _ = fs::remove_file(&bak);
            }
        }
        let _ = fs::remove_file(dir.join("spawn.ini"));
        let _ = fs::remove_file(dir.join("spawnmap.ini"));
    }
}

/// Restores an orphaned `config.toml.launcher-bak` on startup if the launcher previously
/// exited or crashed while a macOS `.app` bundle launch was active.
pub fn recover_orphaned_bundle_config(vera_bin: Option<&str>) {
    recover_orphaned_bundle_config_in_dir(&vera_data_dir(vera_bin));
}

/// Runs `vera20k --probe --version` and parses the single JSON line on stdout.
/// Never falls back to bare `--version`, which starts the GUI game on older builds.
pub fn query_version(vera_bin: &str) -> Result<Value, String> {
    if !Path::new(vera_bin).is_file() {
        return Err(format!("VERA20k binary not found: {vera_bin}"));
    }

    let out = new_headless_command(vera_bin)
        .args(["--probe", "--version"])
        .output()
        .map_err(|e| format!("Failed to run vera20k --probe --version: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "vera20k --probe --version failed: {}",
            stderr.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_json_line(&stdout)
}

/// Runs `vera20k --probe` against the configured game folder, mod, and optional map.
pub fn run_probe(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
) -> Result<Value, String> {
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
) -> Result<Value, String> {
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
) -> Result<Value, String> {
    run_probe_with_options(vera_bin, ra2_dir, mod_folder, map_file, room, None)
}

fn is_unsupported_probe_lang_error(stderr: &str) -> bool {
    let low = stderr.to_ascii_lowercase();
    low.contains("unexpected probe argument") && low.contains("--lang")
}

fn validate_probe_lang(lang: Option<&str>) -> Result<Option<&str>, String> {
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

fn run_probe_with_options(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_file: Option<&str>,
    room: Option<&ProbeRoom<'_>>,
    lang: Option<&str>,
) -> Result<Value, String> {
    if !Path::new(vera_bin).is_file() {
        return Err(format!("VERA20k binary not found: {vera_bin}"));
    }

    let clean_lang = validate_probe_lang(lang)?;
    let run_once = |with_lang: Option<&str>| -> Result<(bool, String, String), String> {
        let mut cmd = new_headless_command(vera_bin);
        cmd.arg("--probe");
        if let Some(dir) = ra2_dir.filter(|s| !s.trim().is_empty()) {
            cmd.args(["--ra2-dir", dir]);
        }
        match mod_folder.filter(|s| !s.trim().is_empty()) {
            Some(m) => {
                cmd.args(["--mod", m]);
            }
            None => {
                cmd.arg("--no-mod");
            }
        }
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
            return parse_json_line(&retry_stdout);
        }
        return Err(format!("vera20k --probe failed: {}", stderr.trim()));
    }

    parse_json_line(&stdout)
}

/// Builds a `[RandomMap]` `.SED` file body for `vera20k --generate-map --sed`.
pub fn build_random_map_sed(opts: &RandomMapOptions) -> String {
    let size = opts.size.min(7);
    let players = opts.players.clamp(2, 120);
    let seed = opts.seed.min(65535);
    let map_type = opts.map_type.min(4);
    let theater = opts.theater.min(1);
    let mut lines = vec![
        "[RandomMap]".to_string(),
        format!("Width={size}"),
        format!("Height={size}"),
        format!("NumPlayers={players}"),
        format!("Seed={seed}"),
        format!("MapType={map_type}"),
        format!("Theater={theater}"),
    ];
    if let Some(t) = opts.time {
        lines.push(format!("Time={}", t.min(3)));
    }
    if let Some(res) = opts.resources {
        lines.push(format!("Resources={}", res.min(3)));
    }
    if let Some(v) = opts.water_amount {
        lines.push(format!("WaterAmount={}", v.min(100)));
    }
    if let Some(v) = opts.ruggedness {
        lines.push(format!("Ruggedness={}", v.min(100)));
    }
    if let Some(v) = opts.vegetation {
        lines.push(format!("Vegetation={}", v.min(100)));
    }
    if let Some(v) = opts.tiberium {
        lines.push(format!("Tiberium={}", v.clamp(1, 100)));
    }
    if let Some(v) = opts.region_size {
        lines.push(format!("RegionSize={}", v.min(100)));
    }
    if let Some(v) = opts.accessibility {
        lines.push(format!("Accessibility={}", v.min(100)));
    }
    lines.push(format!(
        "VeraFair={}",
        if opts.fair_starts { "yes" } else { "no" }
    ));
    if let Some(v) = opts.tech_buildings.filter(|&v| v > 0) {
        lines.push(format!("VeraTechBuildings={}", v.min(100)));
    }
    if let Some(v) = opts.derelicts.filter(|&v| v > 0) {
        lines.push(format!("VeraDerelicts={}", v.min(100)));
    }
    if let Some(v) = opts.damage.filter(|&v| v > 0) {
        lines.push(format!("VeraDamage={}", v.min(100)));
    }
    if let Some(v) = opts.civilians.filter(|&v| v > 0) {
        lines.push(format!("VeraCivilians={}", v.min(100)));
    }
    if let Some(v) = opts.animals.filter(|&v| v > 0) {
        lines.push(format!("VeraAnimals={}", v.min(100)));
    }
    if let Some(v) = opts.wild.filter(|&v| v > 0) {
        lines.push(format!("VeraWild={}", v.min(100)));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Runs `vera20k --generate-map` using either a `VR1-…` share code or structured options.
pub fn run_generate_map(req: &GenerateMapRequest) -> Result<Value, String> {
    if !Path::new(&req.vera_bin).is_file() {
        return Err(format!("VERA20k binary not found: {}", req.vera_bin));
    }
    if !Path::new(&req.ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {}", req.ra2_dir));
    }

    let work_dir = app_data_dir().join("runs").join("gen-map");
    fs::create_dir_all(&work_dir).map_err(|e| format!("Failed to create gen-map dir: {e}"))?;
    fs::write(
        work_dir.join("config.toml"),
        build_config_toml(&req.ra2_dir, None),
    )
    .map_err(|e| format!("Failed to write gen-map config.toml: {e}"))?;

    let out_dir = app_data_dir().join("generated-maps");
    fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Failed to create generated-maps dir: {e}"))?;

    let ts = now_unix_ms();
    let mut cmd = new_headless_command(&req.vera_bin);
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
        match req.mod_folder.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(m) => {
                cmd.args(["--mod", m]);
            }
            None => {
                cmd.arg("--no-mod");
            }
        }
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
        match req.mod_folder.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(m) => {
                cmd.args(["--mod", m]);
            }
            None => {
                cmd.arg("--no-mod");
            }
        }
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

    let mut val = parse_json_line(&String::from_utf8_lossy(&out.stdout))?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "outputPath".to_string(),
            Value::String(out_map.to_string_lossy().to_string()),
        );
        obj.insert("filename".to_string(), Value::String(out_filename));
    }
    Ok(val)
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

struct BundleConfigBackup {
    config_path: PathBuf,
    backup_path: PathBuf,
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
) -> Result<LaunchResponse, String> {
    let exe_path = Path::new(vera_bin);
    if !exe_path.is_file() {
        return Err(format!("VERA20k binary not found: {vera_bin}"));
    }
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
    let mut config_backup: Option<BundleConfigBackup> = None;

    let work_dir_res: Result<PathBuf, String> = if use_bundle_dir {
        (|| {
            let dir = vera_data_dir(Some(vera_bin));
            fs::create_dir_all(&dir)
                .map_err(|e| format!("Failed to create VERA20k data dir: {e}"))?;

            let cfg_path = dir.join("config.toml");
            let bak_path = dir.join(BUNDLE_CONFIG_BAK);
            if !cfg_path.is_file() {
                fs::write(
                    &cfg_path,
                    build_config_toml_with_settings(
                        ra2_dir,
                        None,
                        Some(&launcher_cfg.player_name),
                        &launcher_cfg.engine_settings,
                    ),
                )
                .map_err(|e| format!("Failed to write initial config.toml: {e}"))?;
            } else {
                let orig_bytes = fs::read(&cfg_path)
                    .map_err(|e| format!("Failed to read config.toml for backup: {e}"))?;
                let orig_text = String::from_utf8_lossy(&orig_bytes);
                let patched = patch_config_toml_with_settings(
                    &orig_text,
                    ra2_dir,
                    Some(&launcher_cfg.player_name),
                    &launcher_cfg.engine_settings,
                );
                if patched != orig_text.as_ref() {
                    // Persist backup to disk first so a launcher crash can never lose config.toml.
                    if !bak_path.is_file() {
                        fs::write(&bak_path, &orig_bytes)
                            .map_err(|e| format!("Failed to write config.toml backup: {e}"))?;
                    }
                    let backup = BundleConfigBackup {
                        config_path: cfg_path.clone(),
                        backup_path: bak_path.clone(),
                    };
                    if let Err(e) = fs::write(&cfg_path, patched) {
                        if let Ok(bytes) = fs::read(&bak_path) {
                            let _ = fs::write(&cfg_path, bytes);
                        }
                        let _ = fs::remove_file(&bak_path);
                        return Err(format!("Failed to write temporary config.toml: {e}"));
                    }
                    config_backup = Some(backup);
                }
            }

            let _ = fs::remove_file(dir.join("spawn_result.json"));
            Ok(dir)
        })()
    } else {
        (|| {
            let runs_root = app_data_dir().join("runs");
            let dir = runs_root.join(format!("spawn-{}", now_unix_ms()));
            fs::create_dir_all(&dir).map_err(|e| format!("Failed to create run dir: {e}"))?;
            prune_old_runs(&runs_root, "spawn-", KEPT_RUNS);
            fs::write(
                dir.join("config.toml"),
                build_config_toml_with_settings(
                    ra2_dir,
                    mod_folder,
                    Some(&launcher_cfg.player_name),
                    &launcher_cfg.engine_settings,
                ),
            )
            .map_err(|e| format!("Failed to write run config.toml: {e}"))?;
            Ok(dir)
        })()
    };

    let work_dir = match work_dir_res {
        Ok(d) => d,
        Err(e) => {
            cleanup_staged_files(&vera_data_dir(Some(vera_bin)), false, false, use_bundle_dir, config_backup);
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
        cleanup_staged_files(&work_dir, staged_spawn, staged_map, use_bundle_dir, config_backup);
        running.cancel_reservation();
        return Err(err);
    }

    let mut cmd = Command::new(vera_bin);
    cmd.current_dir(&work_dir);
    let mut preview_parts = vec![format!("\"{vera_bin}\"")];
    if let Some(m) = mod_folder.filter(|s| !s.trim().is_empty()) {
        cmd.args(["--mod", m.trim()]);
        preview_parts.push(format!("--mod \"{}\"", m.trim()));
    } else {
        cmd.arg("--no-mod");
        preview_parts.push("--no-mod".to_string());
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
            cleanup_staged_files(&work_dir, staged_spawn, staged_map, use_bundle_dir, config_backup);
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

    let app_clone = app.clone();
    let running_clone = running.clone();
    let mode_owned = mode.to_string();
    let label_owned = label.to_string();
    let work_dir_clone = work_dir.clone();
    let spawn_ini_owned = spawn_ini_text.map(String::from);

    std::thread::spawn(move || {
        let exit_code = match child.wait() {
            Ok(status) => status.code().unwrap_or(1),
            Err(_) => 1,
        };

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
            config_backup,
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

fn cleanup_staged_files(
    work_dir: &Path,
    staged_spawn: bool,
    staged_map: bool,
    use_bundle_dir: bool,
    config_backup: Option<BundleConfigBackup>,
) {
    if staged_spawn {
        let _ = fs::remove_file(work_dir.join("spawn.ini"));
        let _ = fs::remove_file(work_dir.join(ROOM_FILE));
    }
    if staged_map && use_bundle_dir {
        let _ = fs::remove_file(work_dir.join("spawnmap.ini"));
    }
    if let Some(backup) = config_backup {
        if let Ok(bytes) = fs::read(&backup.backup_path) {
            if fs::write(&backup.config_path, bytes).is_ok() {
                let _ = fs::remove_file(&backup.backup_path);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_skirmish_req() -> SkirmishLaunchRequest {
        SkirmishLaunchRequest {
            vera_bin: "vera20k".into(),
            ra2_dir: "/ra2".into(),
            map_path: "/maps/test.map".into(),
            scenario: "test.map".into(),
            player_name: "Halvor".into(),
            game_mode: 1,
            game_speed: 0,
            credits: 10000,
            unit_count: 10,
            tech_level: 10,
            short_game: true,
            superweapons: false,
            mcv_repacks: true,
            bases: true,
            crates: false,
            bridge_destroy: true,
            build_off_ally: false,
            fog_of_war: false,
            multi_engineer: false,
            harvester_truce: false,
            allies_allowed: true,
            mod_folder: None,
            selectable_country_indices: vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
            expected_version: None,
            expected_rules_digest: None,
            expected_map_digest: None,
            seats: vec![
                SkirmishSeat {
                    name: "Halvor".into(),
                    is_ai: false,
                    side_index: 0,
                    color_index: 2,
                    team: 0,
                    start: 1,
                    ai_difficulty: 1,
                },
                SkirmishSeat {
                    name: "VERA AI #1".into(),
                    is_ai: true,
                    side_index: 5,
                    color_index: 1,
                    team: 1,
                    start: 5,
                    ai_difficulty: 0,
                },
            ],
        }
    }

    #[test]
    fn toml_emits_paths_header_and_escapes_windows_backslashes() {
        let toml = build_config_toml(r"C:\Games\Command & Conquer Red Alert II", Some("mo336"));
        assert!(toml.starts_with("[paths]\n"));
        assert!(toml.contains(r#"ra2_dir = "C:\\Games\\Command & Conquer Red Alert II""#));
        assert!(toml.contains(r#"mod = "mo336""#));
    }

    #[test]
    fn skirmish_spawn_ini_emits_required_flags_teams_and_spawns() {
        let req = sample_skirmish_req();
        let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
        assert!(ini.contains("Scenario=spawnmap.ini"));
        assert!(ini.contains("SpecialHouseIsAlly=No"));
        assert!(ini.contains("GameMode=1"));
        assert!(ini.contains("AIPlayers=1"));
        assert!(ini.contains("ShortGame=Yes"));
        assert!(ini.contains("Superweapons=No"));
        assert!(ini.contains("[HouseHandicaps]\nMulti2=0"));
        assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=4"));
        assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1"));
    }

    #[test]
    fn skirmish_spawn_ini_keeps_house_teams_when_midgame_allies_off_and_omits_in_ffa() {
        let mut req = sample_skirmish_req();
        req.allies_allowed = false;
        let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
        assert!(ini.contains("AlliesAllowed=No"));
        assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1"));

        let mut ffa = sample_skirmish_req();
        ffa.game_mode = 2;
        ffa.allies_allowed = true;
        let ffa_ini = build_skirmish_spawn_ini_with_seed(&ffa, 42).unwrap();
        assert!(ffa_ini.contains("GameMode=2"));
        assert!(!ffa_ini.contains("[HouseTeams]"));
    }

    #[test]
    fn skirmish_spawn_ini_resolves_random_countries() {
        let mut req = sample_skirmish_req();
        req.seats[0].side_index = -1;
        req.seats[1].side_index = -1;
        req.selectable_country_indices = vec![3, 7, 9];
        let ini = build_skirmish_spawn_ini_with_seed(&req, 999).unwrap();
        assert!(!ini.contains("Side=-1"));
        assert!(!ini.contains("Multi2=-1"));
        let side_line = ini.lines().find(|l| l.starts_with("Side=")).unwrap();
        let val: u32 = side_line.strip_prefix("Side=").unwrap().parse().unwrap();
        assert!(req.selectable_country_indices.contains(&val));
    }

    #[test]
    fn skirmish_spawn_ini_rejects_all_allied_teams() {
        let mut req = sample_skirmish_req();
        req.seats[0].team = 0;
        req.seats[1].team = 0;
        let err = build_skirmish_spawn_ini_with_seed(&req, 1).unwrap_err();
        assert!(err.contains("same team"));
    }

    #[test]
    fn campaign_spawn_ini_marks_single_player() {
        let ini = build_campaign_spawn_ini(&CampaignLaunchRequest {
            vera_bin: "vera20k".into(),
            ra2_dir: "/ra2".into(),
            scenario: "ALL01UMD.MAP".into(),
            difficulty: 1,
            game_speed: Some(4),
            mod_folder: None,
        });
        assert!(ini.contains("Scenario=ALL01UMD.MAP"));
        assert!(ini.contains("IsSinglePlayer=Yes"));
        assert!(ini.contains("DifficultyModeHuman=1"));
        assert!(ini.contains("DifficultyModeComputer=1"));
        assert!(ini.contains("GameSpeed=4"));
    }

    #[test]
    fn random_map_sed_formats_valid_section() {
        let sed = build_random_map_sed(&RandomMapOptions {
            seed: 4242,
            players: 4,
            size: 2,
            map_type: 1,
            theater: 1,
            fair_starts: true,
            ..Default::default()
        });
        assert!(sed.starts_with("[RandomMap]\n"));
        assert!(sed.contains("Width=2\nHeight=2\n"));
        assert!(sed.contains("NumPlayers=4\n"));
        assert!(sed.contains("Seed=4242\n"));
        assert!(sed.contains("VeraFair=yes\n"));
        assert!(!sed.contains("VeraTechBuildings="));

        let full = build_random_map_sed(&RandomMapOptions {
            seed: 9999,
            players: 30,
            size: 7,
            map_type: 3,
            theater: 0,
            fair_starts: true,
            time: Some(2),
            resources: Some(3),
            water_amount: Some(15),
            ruggedness: Some(30),
            vegetation: Some(40),
            tiberium: Some(75),
            region_size: Some(60),
            accessibility: Some(90),
            tech_buildings: Some(50),
            derelicts: Some(25),
            damage: Some(35),
            civilians: Some(10),
            animals: Some(20),
            wild: Some(45),
        });
        assert!(full.contains("Width=7\nHeight=7\nNumPlayers=30\n"));
        assert!(full.contains("Time=2\nResources=3\n"));
        assert!(full.contains("WaterAmount=15\nRuggedness=30\nVegetation=40\nTiberium=75\nRegionSize=60\nAccessibility=90\n"));
        assert!(full.contains("VeraTechBuildings=50\nVeraDerelicts=25\nVeraDamage=35\nVeraCivilians=10\nVeraAnimals=20\nVeraWild=45\n"));
    }

    #[test]
    fn parse_json_line_extracts_last_json_object() {
        let sample = "some log line\n{\"version\":\"0.4.6:abc\",\"generate_map\":true}\n";
        let v = parse_json_line(sample).unwrap();
        assert_eq!(v["version"], "0.4.6:abc");
        assert_eq!(v["generate_map"], true);
    }

    #[test]
    fn detects_window_ready_lines_in_engine_log() {
        assert!(log_indicates_window_ready(
            "[2026-12-05T11:48:42Z INFO vera20k::app::handler] Initialization complete\n"
        ));
        assert!(log_indicates_window_ready(
            "External launch: match on screen at frame 1\n"
        ));
        assert!(!log_indicates_window_ready(
            "[2026-12-05T11:48:39Z INFO vera20k::app::initialize] Loading archives\n"
        ));
    }

    #[test]
    fn patch_config_toml_preserves_other_sections_and_comments() {
        let orig = "# User settings\n[graphics]\nfullscreen = true\n\n[paths]\n# old path\nra2_dir = \"/old/ra2\"\nmod = \"mo336\"\n\n[gameplay]\nscroll_rate = 5\n";
        let patched = patch_config_toml_ra2_dir(orig, r"C:\Games\RA2");
        assert!(patched.contains("# User settings"));
        assert!(patched.contains("[graphics]\nfullscreen = true"));
        assert!(patched.contains(r#"ra2_dir = "C:\\Games\\RA2""#));
        assert!(patched.contains("mod = \"mo336\""));
        assert!(patched.contains("[gameplay]\nscroll_rate = 5"));
        assert!(!patched.contains("/old/ra2"));

        let no_paths = "[graphics]\nvsync = false\n";
        let appended = patch_config_toml_ra2_dir(no_paths, "/new/ra2");
        assert!(appended.contains("[graphics]\nvsync = false"));
        assert!(appended.contains("[paths]\nra2_dir = \"/new/ra2\""));
    }

    #[test]
    fn build_and_patch_config_toml_with_settings_preserve_ini_and_avoid_duplicates() {
        let settings = EngineSettings {
            extra_animations: false,
            translucent_fog: true,
            high_terrain_building_lift: true,
            pause_on_focus_loss: true,
            input_delay_ticks: 9,
        };
        let built = build_config_toml_with_settings("/games/ra2", Some("mo336"), Some("Halvor"), &settings);
        assert!(built.contains("[paths]\nra2_dir = \"/games/ra2\"\nmod = \"mo336\""));
        assert!(built.contains("extra_animations = false"));
        assert!(built.contains("translucent_fog = true"));
        assert!(built.contains("high_terrain_building_lift = true"));
        assert!(built.contains("input_delay_ticks = 9"));
        assert!(built.contains("pause_on_focus_loss = true"));
        assert!(built.contains("[profile]\nname = \"Halvor\""));

        let existing = "# Keep comment\n[ini]\nprofile = \"custom\"\nrules = \"my.ini\"\n\n[graphics]\nextra_animations = true\n\n[paths]\nra2_dir = \"/old\"\n";
        let patched = patch_config_toml_with_settings(existing, "/new/ra2", Some("Commander"), &settings);
        assert!(patched.contains("# Keep comment"));
        assert!(patched.contains("[ini]\nprofile = \"custom\"\nrules = \"my.ini\""));
        assert!(patched.contains("ra2_dir = \"/new/ra2\""));
        assert!(!patched.contains("ra2_dir = \"/old\""));
        assert_eq!(patched.matches("extra_animations =").count(), 1);
        assert!(patched.contains("extra_animations = false"));
        assert!(patched.contains("translucent_fog = true"));
        assert!(patched.contains("high_terrain_building_lift = true"));
        assert!(patched.contains("[gameplay]\ninput_delay_ticks = 9\npause_on_focus_loss = true"));
        assert!(patched.contains("[profile]\nname = \"Commander\""));
    }

    #[test]
    fn running_engine_atomic_reservation_and_stop_cancellation() {
        let engine = RunningEngine::default();
        assert!(engine.current().is_none());
        assert!(!engine.busy());

        // First reservation succeeds; concurrent reservation fails atomically.
        engine.try_reserve("Skirmish A").unwrap();
        let err = engine.try_reserve("Skirmish B").unwrap_err();
        assert!(err.contains("Skirmish A"));
        // A game still starting is busy, though not yet running.
        assert!(engine.current().is_none());
        assert!(engine.busy());

        // Cancelling reservation frees the slot.
        engine.cancel_reservation();
        assert!(!engine.busy());
        engine.try_reserve("Skirmish B").unwrap();

        let state = EngineRunningState {
            pid: 4242,
            mode: "skirmish".into(),
            label: "Skirmish B".into(),
            run_dir: "/tmp/run".into(),
            started_epoch_ms: 1234,
        };
        engine.activate(state.clone());
        assert_eq!(engine.current().unwrap().pid, 4242);
        assert!(engine.busy());
        assert!(engine.try_reserve("Skirmish C").is_err());

        // Marking stop returns PID and release_and_take_stopped reports true.
        assert_eq!(engine.mark_stop_requested(), Some(4242));
        assert!(engine.release_and_take_stopped(4242));
        assert!(engine.current().is_none());
        assert!(!engine.busy());
        engine.try_reserve("Skirmish C").unwrap();
    }

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl std::ops::Deref for TempDirGuard {
        type Target = Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl AsRef<Path> for TempDirGuard {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    fn make_temp_dir(name: &str) -> TempDirGuard {
        let dir = std::env::temp_dir().join(format!(
            "vera20k_launcher_test_{}_{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    #[test]
    fn recover_orphaned_bundle_config_restores_backup_and_cleans_staged_files() {
        let dir = make_temp_dir("recover_bundle_cfg");
        let orig = "# Original\n[graphics]\nfullscreen = true\n\n[paths]\nra2_dir = \"/orig/ra2\"\n";
        let modified = "[paths]\nra2_dir = \"/temp/ra2\"\n";
        fs::write(dir.join("config.toml"), modified).unwrap();
        fs::write(dir.join(BUNDLE_CONFIG_BAK), orig).unwrap();
        fs::write(dir.join("spawn.ini"), "[Settings]\nScenario=spawnmap.ini\n").unwrap();
        fs::write(dir.join("spawnmap.ini"), "[Basic]\nName=Test\n").unwrap();

        recover_orphaned_bundle_config_in_dir(&dir);

        assert_eq!(fs::read_to_string(dir.join("config.toml")).unwrap(), orig);
        assert!(!dir.join(BUNDLE_CONFIG_BAK).exists());
        assert!(!dir.join("spawn.ini").exists());
        assert!(!dir.join("spawnmap.ini").exists());

        // Calling again with no backup leaves config.toml untouched.
        let updated = "# Newer\n[paths]\nra2_dir = \"/newer/ra2\"\n";
        fs::write(dir.join("config.toml"), updated).unwrap();
        recover_orphaned_bundle_config_in_dir(&dir);
        assert_eq!(fs::read_to_string(dir.join("config.toml")).unwrap(), updated);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_old_runs_keeps_matching_prefix_and_leaves_other_dirs_untouched() {
        let root = make_temp_dir("prune_runs");
        for i in 0..7 {
            fs::create_dir_all(root.join(format!("spawn-{i}"))).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        for i in 0..2 {
            fs::create_dir_all(root.join(format!("replay-{i}"))).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        fs::create_dir_all(root.join("custom-dir")).unwrap();

        prune_old_runs(&root, "spawn-", 5);

        // Oldest two (spawn-0, spawn-1) must be removed; newest five (spawn-2..=6) must survive.
        assert!(!root.join("spawn-0").exists());
        assert!(!root.join("spawn-1").exists());
        for i in 2..7 {
            assert!(root.join(format!("spawn-{i}")).is_dir());
        }
        assert!(root.join("replay-0").is_dir());
        assert!(root.join("replay-1").is_dir());
        assert!(root.join("custom-dir").is_dir());

        prune_old_runs(&root, "replay-", 1);
        assert!(!root.join("replay-0").exists());
        assert!(root.join("replay-1").is_dir());
        assert!(root.join("custom-dir").is_dir());
    }

    #[test]
    fn handoff_log_snapshot_ignores_stale_unchanged_log() {
        let now = SystemTime::now();
        let threshold = now.checked_sub(Duration::from_millis(200)).unwrap();
        let older = threshold.checked_sub(Duration::from_secs(2)).unwrap();

        // Identical (mtime, len) even when mtime >= threshold must NOT trigger (rapid relaunch).
        assert!(!is_fresh_log_update(
            Some((now, 100)),
            Some((now, 100)),
            threshold
        ));
        // Updated length with fresh mtime MUST trigger.
        assert!(is_fresh_log_update(
            Some((now, 100)),
            Some((now, 180)),
            threshold
        ));
        // Changed size but stale mtime < threshold must NOT trigger.
        assert!(!is_fresh_log_update(
            Some((older, 100)),
            Some((older, 180)),
            threshold
        ));
        // No prior log, new fresh log MUST trigger.
        assert!(is_fresh_log_update(None, Some((now, 128)), threshold));
        // Missing current log must NOT trigger.
        assert!(!is_fresh_log_update(Some((now, 100)), None, threshold));

        let dir = make_temp_dir("log_snapshot");
        assert!(snapshot_engine_log(&dir).is_none());
        fs::create_dir_all(dir.join("logs")).unwrap();
        fs::write(dir.join("logs").join("ra2.log"), "hello world").unwrap();
        let snap = snapshot_engine_log(&dir).unwrap();
        assert_eq!(snap.1, 11);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skirmish_spawn_ini_preserves_country_indices_and_expected_digests() {
        let mut req = sample_skirmish_req();
        req.seats = vec![
            SkirmishSeat {
                name: "Halvor".into(),
                is_ai: false,
                side_index: 5, // Libya
                color_index: 0,
                team: 0,
                start: 1,
                ai_difficulty: 1,
            },
            SkirmishSeat {
                name: "AI_Iraq".into(),
                is_ai: true,
                side_index: 6, // Iraq
                color_index: 1,
                team: 1,
                start: 2,
                ai_difficulty: 0,
            },
            SkirmishSeat {
                name: "AI_Cuba".into(),
                is_ai: true,
                side_index: 7, // Cuba
                color_index: 2,
                team: 1,
                start: 3,
                ai_difficulty: 1,
            },
            SkirmishSeat {
                name: "AI_Russia".into(),
                is_ai: true,
                side_index: 8, // Russia
                color_index: 3,
                team: 1,
                start: 4,
                ai_difficulty: 2,
            },
            SkirmishSeat {
                name: "AI_Yuri".into(),
                is_ai: true,
                side_index: 9, // Yuri
                color_index: 4,
                team: 1,
                start: 5,
                ai_difficulty: 0,
            },
        ];
        let valid_sha = "a".repeat(64);
        let valid_map_sha = "b".repeat(64);
        req.expected_version = Some("0.4.6:abc1234".into());
        req.expected_rules_digest = Some(valid_sha.clone());
        req.expected_map_digest = Some(valid_map_sha.clone());

        let ini = build_skirmish_spawn_ini_with_seed(&req, 7).unwrap();
        assert!(ini.contains("SpecialHouseIsAlly=No"));
        assert!(ini.contains("Side=5\n"));
        assert!(ini.contains("Multi2=6\n"));
        assert!(ini.contains("Multi3=7\n"));
        assert!(ini.contains("Multi4=8\n"));
        assert!(ini.contains("Multi5=9\n"));
        assert!(ini.contains("ExpectedVersion=0.4.6:abc1234\n"));
        assert!(ini.contains(&format!("ExpectedRulesDigest={valid_sha}\n")));
        assert!(ini.contains(&format!("ExpectedMapDigest={valid_map_sha}\n")));

        // Short/invalid digests must be omitted.
        req.expected_rules_digest = Some("tooshort".into());
        req.expected_map_digest = Some("not64".into());
        let ini2 = build_skirmish_spawn_ini_with_seed(&req, 7).unwrap();
        assert!(!ini2.contains("ExpectedRulesDigest="));
        assert!(!ini2.contains("ExpectedMapDigest="));
    }

    #[cfg(unix)]
    #[test]
    fn query_version_uses_probe_version_and_never_falls_back() {
        use std::os::unix::fs::PermissionsExt;

        let dir = make_temp_dir("query_version_no_fallback");
        let log_file = dir.join("invocations.log");
        let fail_script = dir.join("fake_fail_vera.sh");
        fs::write(
            &fail_script,
            format!("#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n", log_file.display()),
        )
        .unwrap();
        fs::set_permissions(&fail_script, fs::Permissions::from_mode(0o755)).unwrap();

        let err = query_version(fail_script.to_str().unwrap()).unwrap_err();
        assert!(err.contains("--probe --version"));
        let logged = fs::read_to_string(&log_file).unwrap();
        let lines: Vec<&str> = logged.lines().collect();
        assert_eq!(lines, vec!["--probe --version"]);

        let ok_script = dir.join("fake_ok_vera.sh");
        fs::write(
            &ok_script,
            "#!/bin/sh\necho '{\"version\":\"0.4.6:abc1234\"}'\n",
        )
        .unwrap();
        fs::set_permissions(&ok_script, fs::Permissions::from_mode(0o755)).unwrap();

        let val = query_version(ok_script.to_str().unwrap()).unwrap();
        assert_eq!(val["version"], "0.4.6:abc1234");

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn run_probe_passes_no_mod_or_mod_and_paths() {
        use std::os::unix::fs::PermissionsExt;

        let dir = make_temp_dir("run_probe_args");
        let script = dir.join("fake_probe.sh");
        fs::write(
            &script,
            "#!/bin/sh\nprintf '{\"args\":\"%s\"}\\n' \"$*\"\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let v1 = run_probe(
            script.to_str().unwrap(),
            Some("/fake/ra2"),
            None,
            Some("/fake/a.map"),
        )
        .unwrap();
        let args1 = v1["args"].as_str().unwrap();
        assert!(args1.contains("--probe"));
        assert!(args1.contains("--ra2-dir /fake/ra2"));
        assert!(args1.contains("--no-mod"));
        assert!(args1.contains("--map /fake/a.map"));

        let v2 = run_probe(
            script.to_str().unwrap(),
            Some("/fake/ra2"),
            Some("mo336"),
            None,
        )
        .unwrap();
        let args2 = v2["args"].as_str().unwrap();
        assert!(args2.contains("--mod mo336"));
        assert!(!args2.contains("--no-mod"));

        let v3 = run_probe_with_lang(
            script.to_str().unwrap(),
            Some("/fake/ra2"),
            None,
            None,
            Some("zh-CN"),
        )
        .unwrap();
        let args3 = v3["args"].as_str().unwrap();
        assert!(args3.contains("--lang zh-CN"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn run_probe_with_lang_retries_without_lang_on_older_engine() {
        use std::os::unix::fs::PermissionsExt;

        let dir = make_temp_dir("run_probe_lang_fallback");
        let script = dir.join("old_probe.sh");
        fs::write(
            &script,
            "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = \"--lang\" ]; then\n    echo 'Error: unexpected probe argument \"--lang\"; usage: vera20k --probe' >&2\n    exit 1\n  fi\ndone\nprintf '{\"ok\":true,\"args\":\"%s\"}\\n' \"$*\"\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let v = run_probe_with_lang(
            script.to_str().unwrap(),
            Some("/fake/ra2"),
            None,
            None,
            Some("zh-CN"),
        )
        .unwrap();
        assert_eq!(v["ok"], true);
        let args = v["args"].as_str().unwrap();
        assert!(args.contains("--probe"));
        assert!(!args.contains("--lang"));

        // Non-`--lang` failures must fail directly without running a second subprocess.
        let count_file = dir.join("fail_count.txt");
        let fail_script = dir.join("fail_probe.sh");
        fs::write(
            &fail_script,
            format!(
                "#!/bin/sh\necho x >> \"{}\"\necho 'Error: RA2 directory not found' >&2\nexit 1\n",
                count_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fail_script, fs::Permissions::from_mode(0o755)).unwrap();
        let err = run_probe_with_lang(
            fail_script.to_str().unwrap(),
            Some("/missing/ra2"),
            None,
            None,
            Some("zh-CN"),
        )
        .unwrap_err();
        assert!(err.contains("RA2 directory not found"), "{err}");
        let lines = fs::read_to_string(&count_file).unwrap();
        assert_eq!(lines.lines().count(), 1);

        // Flag-like or malformed language tags are rejected before spawning.
        for bad in ["--version", "-ra2", "--mod", "--ares", "zh CN", "en;id"] {
            let err = run_probe_with_lang(
                script.to_str().unwrap(),
                Some("/fake/ra2"),
                None,
                None,
                Some(bad),
            )
            .unwrap_err();
            assert!(err.contains("Invalid language tag"), "{bad}: {err}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_probe_lang_and_unsupported_error_detection() {
        assert_eq!(validate_probe_lang(None), Ok(None));
        assert_eq!(validate_probe_lang(Some("")), Ok(None));
        assert_eq!(validate_probe_lang(Some("   ")), Ok(None));
        assert_eq!(validate_probe_lang(Some(" zh-CN ")), Ok(Some("zh-CN")));
        assert_eq!(validate_probe_lang(Some("pt_BR")), Ok(Some("pt_BR")));
        let len_32 = "a".repeat(32);
        let len_33 = "a".repeat(33);
        assert_eq!(validate_probe_lang(Some(&len_32)), Ok(Some(len_32.as_str())));
        assert!(validate_probe_lang(Some(&len_33)).is_err());
        for bad in ["--version", "-ra2", "--mod", "--ares", "1en", "zh CN", "en;id"] {
            assert!(validate_probe_lang(Some(bad)).is_err(), "{bad}");
        }
        assert!(is_unsupported_probe_lang_error(
            "Error: unexpected probe argument \"--lang\"; usage: vera20k --probe"
        ));
        assert!(!is_unsupported_probe_lang_error(
            "Error: RA2 directory not found"
        ));
        assert!(!is_unsupported_probe_lang_error(
            "Error: unexpected probe argument \"--room\""
        ));
    }

    #[test]
    fn patch_config_toml_handles_inline_section_comments_and_control_chars() {
        let existing = "\
[paths] # user paths
ra2_dir = \"/old/ra2\"

[graphics] # user graphics comment
translucent_fog = false

[ini] # custom overrides
foo = \"bar\"
";
        let settings = EngineSettings {
            extra_animations: true,
            translucent_fog: true,
            high_terrain_building_lift: false,
            pause_on_focus_loss: true,
            input_delay_ticks: 10,
        };
        let patched =
            patch_config_toml_with_settings(existing, "/new/ra2", Some("Cmdr\nTest"), &settings);
        assert_eq!(patched.matches("[graphics]").count(), 1);
        assert!(patched.contains("translucent_fog = true"));
        assert!(patched.contains("[ini] # custom overrides"));
        assert!(patched.contains("foo = \"bar\""));
        assert!(patched.contains("name = \"Cmdr\\nTest\""));
    }

    #[test]
    fn skirmish_spawn_ini_allows_up_to_120_houses_and_deduplicates_ai_spawns() {
        let mut seats = vec![SkirmishSeat {
            name: "Halvor".to_string(),
            is_ai: false,
            side_index: 0,
            color_index: 2,
            team: 0,
            start: 1,
            ai_difficulty: 1,
        }];
        for i in 0..19 {
            seats.push(SkirmishSeat {
                name: format!("AI {i}"),
                is_ai: true,
                side_index: 1,
                color_index: (i % 30) as u32,
                team: if i < 9 { 0 } else { 1 },
                // Duplicate explicit start 1 (collides with human) and 2 (collides between AIs)
                start: if i < 2 { 1 } else if i < 4 { 2 } else { 0 },
                ai_difficulty: 1,
            });
        }
        let req = SkirmishLaunchRequest {
            vera_bin: "/bin/vera20k".to_string(),
            ra2_dir: "/ra2".to_string(),
            map_path: "/maps/small4p.map".to_string(),
            scenario: "small4p.map".to_string(),
            player_name: "Halvor".to_string(),
            game_mode: 1,
            game_speed: 8,
            credits: 100000,
            unit_count: 10,
            tech_level: 10,
            short_game: true,
            superweapons: false,
            mcv_repacks: true,
            bases: true,
            crates: false,
            bridge_destroy: true,
            build_off_ally: false,
            fog_of_war: false,
            multi_engineer: false,
            harvester_truce: false,
            allies_allowed: true,
            mod_folder: None,
            selectable_country_indices: vec![0, 1],
            expected_version: None,
            expected_rules_digest: None,
            expected_map_digest: None,
            seats,
        };
        let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
        assert!(ini.contains("AIPlayers=19"));
        assert!(ini.contains("GameSpeed=8"));
        assert!(ini.contains("Credits=100000"));
        assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti4=1\n"));
        let spawn_sec = ini
            .split("[SpawnLocations]")
            .nth(1)
            .unwrap()
            .split("\n\n")
            .next()
            .unwrap();
        assert!(!spawn_sec.contains("Multi2="));
        assert!(!spawn_sec.contains("Multi5="));

        // >120 seats is cleanly rejected
        let mut too_many = req.clone();
        while too_many.seats.len() <= 120 {
            too_many.seats.push(too_many.seats[1].clone());
        }
        assert!(build_skirmish_spawn_ini_with_seed(&too_many, 42).is_err());
    }
}
