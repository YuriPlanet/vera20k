//! Real WASM metered scale/stress fixtures for SkyLyn (task-11).
//!
//! Scope and honesty:
//! - This file lives in `vera20k` (the real VERA20K Host) and drives the
//!   rebuilt SkyLyn Bot WASM through its real `StandardPlayer` simulation slot
//!   and the rebuilt Copilot WASM through a real `ClientModule` + the same
//!   `client_reads`/`check_client_order` Host paths. Guest execution uses the
//!   production fuel meter (500,000 ops per Bot frame; `CLIENT_FRAME_BUDGET`
//!   for a Copilot render frame).
//! - The retail Battle fixture (`RA2_DIR`) supplies the real rules/map/engine.
//!   Host tests are `#[ignore]` because they need retail assets and the rebuilt
//!   WASM artifacts. Missing assets skip unless `VERA20K_REQUIRE_RETAIL_ASSETS`.
//! - Real 1v119 is BLOCKED: the skirmish launch supports at most
//!   `SKIRMISH_PLAYER_SLOT_COUNT = 8` player slots (7 AI slots); there is no
//!   120-seat lobby/map mechanism in this fixture. The JSON records this
//!   explicitly; no synthetic run is ever labelled real 1v119 gameplay.
//! - Bot records `last_frame_ops`, slot linear memory (`memory_bytes`), traps/
//!   status, logs/messages and observable own-house effects. Copilot records
//!   traps/status, messages, actual sent orders, host-call counts and effects;
//!   `ClientModule` currently exposes no public guest ops-used or linear-memory
//!   accessor, so those two fields are explicitly null with a reason.
//! - Config env: `VERA20K_SKYLYN_BOT_WASM`, `VERA20K_TEST_COPILOT_WASM`,
//!   `SKYLYN_SCALE_COUNTS` (default `17,100,1000,5000,10000,20000`), `SKYLYN_SCALE_FRAMES` (30),
//!   `SKYLYN_SCALE_LARGE_FRAMES` (10 for own >200),
//!   `SKYLYN_SCALE_BOT_SEATS` (4, max 7), `SKYLYN_SCALE_MULTI_OWN` (17),
//!   `SKYLYN_SCALE_MAX_HOST_OWN` (default and hard ceiling 5000; larger tiers
//!   are recorded as NOT_RUN_HOST_SPAWN_CAP/OOM-risk and spawn nothing),
//!   `SKYLYN_SCALE_UNIT`, `SKYLYN_SCALE_BUDGETS` (500000,250000,100000),
//!   `SKYLYN_SCALE_COPILOT_HOTKEY` (SkyLynOpening), `SKYLYN_SCALE_RESULTS_DIR`,
//!   `SKYLYN_SCALE_TAG` (current).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use super::client_reads::{self, ClientView, LocalFacts, Viewer};
use super::orders::check_client_order;
use super::tests::session_with_computer;
use super::{ExtModulesSlotExt, ModuleSource, SimExtModulesExt, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::command::{Command, CommandEnvelope, ProductionEvent};
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::skirmish_launch::{AiDifficulty, BotSeat, BotSeatPolicy, LaunchCountry};
use vera20k_wasm_ext::client::{
    self, CLIENT_CAMERA, CLIENT_CURSOR, CLIENT_FRAME_BUDGET, CLIENT_SETTINGS, ClientEvent,
    REF_KIND_CLIENT_GLOBAL, client_event,
};
use vera20k_wasm_ext::{
    ActionParams, ClientHost, ClientModule, FindPage, Invalid, Limits, NAME_HOTKEY, NAME_NOTIFY,
    NodeInit, Order, Query, Source, Status,
};

const MAP: &str = "XMP03T4.MAP";
const SEED: u32 = 0x1269;
const REAL_1V119_STATUS: &str = "BLOCKED";
const REAL_1V119_REASON: &str = "VERA20K skirmish launch supports SKIRMISH_PLAYER_SLOT_COUNT=8 player slots (7 AI slots); no 120-seat lobby/map/room mechanism is available in this fixture";

static SCALE_BOTS_FOLDER: Mutex<()> = Mutex::new(());

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn results_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SKYLYN_SCALE_RESULTS_DIR") {
        return PathBuf::from(dir);
    }
    std::env::temp_dir()
}

fn scale_tag() -> String {
    std::env::var("SKYLYN_SCALE_TAG").unwrap_or_else(|_| "current".to_owned())
}

fn wasm_path(env_name: &str, relative_default: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(env_name) {
        return PathBuf::from(path);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative_default)
}

fn artifact_meta(path: &Path, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "path": path.display().to_string(),
        "bytes": bytes.len(),
        "sha256": crate::util::sha256::sha256_hex(bytes),
    })
}

fn write_outputs(name: &str, json: &serde_json::Value, raw_lines: &[String]) -> (PathBuf, PathBuf) {
    let dir = results_dir();
    let _ = std::fs::create_dir_all(&dir);
    let tag = scale_tag();
    let json_path = dir.join(format!("skylyn-scale-{name}-{tag}.json"));
    let log_path = dir.join(format!("skylyn-scale-{name}-{tag}.log"));
    std::fs::write(&json_path, serde_json::to_string_pretty(json).expect("scale json serializes"))
        .expect("scale json writes");
    std::fs::write(&log_path, raw_lines.join("\n") + "\n").expect("scale log writes");
    (json_path, log_path)
}

fn percentile_nearest_rank(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() { return 0; }
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted[rank.min(sorted.len()) - 1]
}

fn ops_json(samples: &[u64], budget: u64) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let total: u64 = samples.iter().sum();
    let mean = if samples.is_empty() { 0.0 } else { total as f64 / samples.len() as f64 };
    let zero = samples.iter().filter(|&&v| v == 0).count();
    let over = samples.iter().filter(|&&v| v > budget).count();
    serde_json::json!({
        "samples": samples.len(),
        "budget": budget,
        "min": sorted.first().copied().unwrap_or(0),
        "p50": percentile_nearest_rank(&sorted, 50),
        "p95": percentile_nearest_rank(&sorted, 95),
        "p99": percentile_nearest_rank(&sorted, 99),
        "max": sorted.last().copied().unwrap_or(0),
        "mean": mean,
        "total": total,
        "zero_frames": zero,
        "frames_over_budget": over,
        "percentile_method": "nearest-rank on per-frame last_frame_ops",
    })
}

fn ms_json(samples: &[f64]) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pick = |pct: usize| -> f64 {
        if sorted.is_empty() { return 0.0; }
        let rank = (pct * sorted.len()).div_ceil(100).max(1);
        sorted[rank.min(sorted.len()) - 1]
    };
    let total: f64 = samples.iter().sum();
    serde_json::json!({
        "samples": samples.len(),
        "p50": pick(50),
        "p95": pick(95),
        "p99": pick(99),
        "max": sorted.last().copied().unwrap_or(0.0),
        "mean": if samples.is_empty() { 0.0 } else { total / samples.len() as f64 },
        "total_ms": total,
        "note": "external wall-clock measurement only; never drives guest decisions",
    })
}

fn house_index(scene: &HeadlessScenario, name: &str) -> Option<usize> {
    let sim = scene.sim();
    let house = sim.interner().get(name)?;
    sim.houses().order().iter().position(|&id| id == house)
}

fn house_name(scene: &HeadlessScenario, index: usize) -> Option<String> {
    let sim = scene.sim();
    let id = *sim.houses().order().get(index)?;
    Some(sim.interner().resolve(id).to_owned())
}

fn house_money(scene: &HeadlessScenario, name: &str) -> i64 {
    let sim = scene.sim();
    let Some(id) = sim.interner().get(name) else { return 0; };
    sim.houses().get(&id).map_or(0, |h| i64::from(h.economy().available_money()))
}

#[derive(Default)]
struct OwnCensus {
    total: usize,
    units: usize,
    structures: usize,
    by_type: BTreeMap<String, usize>,
    ids: std::collections::BTreeSet<u64>,
}

fn own_census(scene: &HeadlessScenario, name: &str) -> OwnCensus {
    let sim = scene.sim();
    let Some(owner) = sim.interner().get(name) else { return OwnCensus::default(); };
    let mut out = OwnCensus::default();
    for (id, entity) in sim.entities().iter_sorted() {
        if entity.owner() != owner || !sim.entities().is_object_alive(id) { continue; }
        out.total += 1;
        out.ids.insert(id);
        let ty = sim.interner().resolve(entity.type_ref()).to_owned();
        *out.by_type.entry(ty).or_default() += 1;
        if entity.category().is_structure() { out.structures += 1; } else { out.units += 1; }
    }
    out
}

#[derive(Default)]
struct SpawnReport {
    requested_total: usize,
    initial_before: usize,
    spawned: usize,
    final_total: usize,
    unit_type: Option<String>,
    attempts: usize,
    capacity_limited: bool,
}

fn spawn_own_objects(scene: &mut HeadlessScenario, owner_name: &str, target_total: usize, preferred: &str) -> SpawnReport {
    let initial = own_census(scene, owner_name).total;
    let mut report = SpawnReport { requested_total: target_total, initial_before: initial, final_total: initial, ..Default::default() };
    if initial >= target_total { return report; }
    let needed = target_total - initial;
    let candidates: Vec<String> = std::iter::once(preferred.to_owned())
        .chain(["HTNK", "MTNK", "E1", "AMCV"].into_iter().map(str::to_owned))
        .collect();
    let (width, height) = {
        let sim = scene.sim();
        sim.resolved_terrain().map_or((80usize, 80usize), |t| (usize::from(t.width()), usize::from(t.height())))
    };
    let owner_ok = scene.sim().interner().get(owner_name).is_some();
    if !owner_ok { report.capacity_limited = true; return report; }
    for kind in candidates {
        let spawned = {
            let crate::sim::runtime::SimRuntime { simulation: sim, resources } = &mut scene.runtime;
            let rules = &resources.rules;
            let mut spawned = 0usize;
            let mut attempts = 0usize;
            'cells: for y in 0..height {
                for x in 0..width {
                    if spawned >= needed { break 'cells; }
                    attempts += 1;
                    if sim.spawn_object(&kind, owner_name, x as u16, y as u16, 0, rules).is_some() {
                        spawned += 1;
                    }
                }
            }
            (spawned, attempts)
        };
        report.attempts = spawned.1;
        if spawned.0 > 0 {
            report.spawned = spawned.0;
            report.unit_type = Some(kind);
            break;
        }
    }
    report.final_total = own_census(scene, owner_name).total;
    report.capacity_limited = report.spawned < needed;
    report
}

fn collect_log_kv(line: &str, out: &mut BTreeMap<String, String>) {
    for token in line.split_whitespace() {
        let Some((key, value)) = token.split_once('=') else { continue };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { continue; }
        if value.is_empty() { continue; }
        out.insert(key.to_owned(), value.trim_end_matches(',').trim_end_matches(';').to_owned());
    }
}

fn kv_get<'a>(map: &'a BTreeMap<String, String>, keys: &[&str]) -> Option<&'a String> {
    keys.iter().find_map(|key| map.get(*key))
}

struct OpsTrace {
    samples: Vec<u64>,
    memory_bytes_initial: usize,
    memory_bytes_max: usize,
    memory_bytes_final: usize,
    messages: usize,
    message_samples: Vec<String>,
    stopped: Option<(usize, String)>,
    frame_ms: Vec<f64>,
    per_frame: Vec<serde_json::Value>,
    log_scalars: BTreeMap<String, String>,
    last_message_samples: Vec<String>,
    debug_fuel_trace: Vec<serde_json::Value>,
}

fn find_bot_slot(scene: &HeadlessScenario) -> Option<usize> {
    scene.sim().ext_modules().status().iter().position(|(source, _)| *source == ModuleSource::Bot(1))
}

fn bot_scene_with_wasm(bytes: &[u8]) -> Option<Result<HeadlessScenario, String>> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let _folder = SCALE_BOTS_FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scale bots folder");
    let file = "skylyn_scale_bot.wasm";
    std::fs::write(dir.path().join(file), bytes).expect("scale bot file");
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let opponents = [(LaunchCountry::Russia, AiDifficulty::Normal)];
    let mut launch = crate::headless_scenario::battle_session(MAP, &opponents);
    launch.humans[0].set_observer(true);
    launch.humans[0].slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
    let seat = launch.set_bot_seats(vec![BotSeat {
        raw_slot_index: 1,
        file: file.to_owned(),
        sha256: crate::util::sha256::sha256_hex(bytes),
        policy: BotSeatPolicy::StandardPlayer,
    }]);
    let loaded = seat
        .map_err(|error| error.to_string())
        .and_then(|()| MatchLaunchDescriptor::from_resolved(launch).map_err(|error| error.to_string()))
        .and_then(|launch| crate::headless_scenario::load_with_launch(&retail, MAP, SEED, launch));
    crate::bot_files::set_bots_dir(None);
    let _ = std::fs::remove_dir_all(dir.path());
    Some(loaded)
}

fn bot_scene_with_wasm_seats(bytes: &[u8], seats: usize) -> Option<Result<HeadlessScenario, String>> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    let _folder = SCALE_BOTS_FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scale bots folder");
    let digest = crate::util::sha256::sha256_hex(bytes);
    let mut bot_seats = Vec::new();
    for index in 0..seats {
        let file = format!("skylyn_scale_bot_{index}.wasm");
        std::fs::write(dir.path().join(&file), bytes).expect("scale bot file");
        bot_seats.push(BotSeat {
            raw_slot_index: (index + 1) as u8,
            file,
            sha256: digest.clone(),
            policy: BotSeatPolicy::StandardPlayer,
        });
    }
    crate::bot_files::set_bots_dir(Some(dir.path().to_owned()));
    let opponents = vec![(LaunchCountry::Russia, AiDifficulty::Normal); seats];
    let mut launch = crate::headless_scenario::battle_session(MAP, &opponents);
    launch.humans[0].set_observer(true);
    launch.humans[0].slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
    let admitted = launch
        .set_bot_seats(bot_seats)
        .map_err(|error| error.to_string())
        .and_then(|()| MatchLaunchDescriptor::from_resolved(launch).map_err(|error| error.to_string()))
        .and_then(|launch| crate::headless_scenario::load_with_launch(&retail, MAP, SEED, launch));
    crate::bot_files::set_bots_dir(None);
    let _ = std::fs::remove_dir_all(dir.path());
    Some(admitted)
}

fn max_host_own() -> usize {
    env_usize("SKYLYN_SCALE_MAX_HOST_OWN", 5000).clamp(1, 5000)
}

fn tier_frames(target_own: usize, requested_frames: usize) -> usize {
    if target_own > 200 { requested_frames.min(env_usize("SKYLYN_SCALE_LARGE_FRAMES", 10)) } else { requested_frames }
}

fn skipped_host_tier(kind: &str, meta: &serde_json::Value, target_own: usize, frames: usize, max_host_own: usize, raw: &mut Vec<String>) -> serde_json::Value {
    let path = PathBuf::from(meta["path"].as_str().unwrap_or_default());
    let tier_meta = std::fs::read(&path).ok().map(|bytes| artifact_meta(&path, &bytes)).unwrap_or_else(|| meta.clone());
    let reason = format!("real Host spawning {target_own} own objects exceeds SKYLYN_SCALE_MAX_HOST_OWN={max_host_own}: a 10k/20k Host probe grew to ~14GB working set and was killed; real >{max_host_own}-own Host spawn is NOT_RUN/OOM-risk, no objects were spawned. Pure core 20k tests cover capacity separately.");
    raw.push(format!("SKYLYN_SCALE {kind} tier requested_own={target_own} status=NOT_RUN_HOST_SPAWN_CAP spawn_cap={max_host_own} frames_run=0 reason={reason}"));
    serde_json::json!({
        "fixture": format!("real_wasm_retail_headless_{kind}"),
        "real_wasm": false,
        "wasm_artifact_real": true,
        "synthetic": false,
        "executed": false,
        "status": "NOT_RUN_HOST_SPAWN_CAP",
        "oom_risk": true,
        "artifact": tier_meta,
        "artifact_requested_sha256": meta["sha256"].clone(),
        "artifact_changed_during_run": tier_meta["sha256"] != meta["sha256"],
        "requested_own": target_own,
        "host_own_spawn_cap": max_host_own,
        "frames_requested": frames,
        "frames_run": 0,
        "spawn_performed": false,
        "reason": reason,
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        "synthetic_20k": {"status": "separate_pure_core_tests", "note": "pure core 20k tests live in skylyn-vera20k src/core/{projection,intent_queue,work_queue}.rs; never labelled real gameplay"},
    })
}
fn run_multi_bot_tier(meta: &serde_json::Value, seats_requested: usize, own_target: usize, frames: usize, raw: &mut Vec<String>) -> serde_json::Value {
    let seats = seats_requested.clamp(1, crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT);
    let artifact_path = meta["path"].as_str().map(PathBuf::from).unwrap_or_else(|| wasm_path("VERA20K_SKYLYN_BOT_WASM", "../skylyn-vera20k/adapters/vera20k-bot/target/wasm32-unknown-unknown/release/skylyn_bot.wasm"));
    let bytes = std::fs::read(&artifact_path).expect("scale multi-bot wasm reads");
    let tier_meta = artifact_meta(&artifact_path, &bytes);
    let mut scene = match bot_scene_with_wasm_seats(&bytes, seats) {
        Some(Ok(scene)) => scene,
        Some(Err(error)) => panic!("real {seats}-seat bot scale scene loads: {error}"),
        None => panic!("retail RA2_DIR assets are required for the real bot multi-seat fixture"),
    };
    let unit_pref = std::env::var("SKYLYN_SCALE_UNIT").unwrap_or_else(|_| "HTNK".to_owned());
    let mut houses = Vec::new();
    let mut spawns = Vec::new();
    let mut initial_census = Vec::new();
    for index in 0..seats {
        let house = format!("Computer{}", index + 1);
        let Some(house_idx) = house_index(&scene, &house) else { break };
        let owner_name = house_name(&scene, house_idx).unwrap_or_else(|| house.clone());
        let spawn = spawn_own_objects(&mut scene, &owner_name, own_target, &unit_pref);
        let census = own_census(&scene, &owner_name);
        initial_census.push(census.total);
        spawns.push(serde_json::json!({"house": owner_name, "requested_own": own_target, "spawned": spawn.spawned, "final_total": spawn.final_total, "initial_before": spawn.initial_before, "unit_type": spawn.unit_type, "capacity_limited": spawn.capacity_limited}));
        houses.push(owner_name);
    }
    let slots: Vec<(usize, ModuleSource, String)> = scene
        .sim()
        .ext_modules()
        .status()
        .into_iter()
        .enumerate()
        .filter_map(|(slot, (source, _))| match source { ModuleSource::Bot(raw) => Some((slot, source, format!("Bot({raw})"))), _ => None })
        .collect();
    let initial_memory: Vec<usize> = scene.sim().ext_modules().memory_bytes();
    let mut per_seat_ops: Vec<Vec<u64>> = vec![Vec::new(); slots.len()];
    let mut per_seat_mem_max: Vec<usize> = slots.iter().map(|(slot, _, _)| initial_memory.get(*slot).copied().unwrap_or(0)).collect();
    let mut per_seat_status: Vec<Option<String>> = vec![None; slots.len()];
    let mut per_frame: Vec<serde_json::Value> = Vec::new();
    let mut frame_ms: Vec<f64> = Vec::new();
    let mut frames_run = 0usize;
    for frame in 1..=frames {
        let started = Instant::now();
        scene.tick();
        let wall = started.elapsed().as_secs_f64() * 1000.0;
        frame_ms.push(wall);
        frames_run = frame;
        let (last_ops, mem, statuses) = {
            let ex = scene.sim().ext_modules();
            (ex.last_frame_ops(), ex.memory_bytes(), ex.status())
        };
        let _ = scene.runtime.simulation.ext_modules_mut().take_log();
        let mut actual_fuel_by_slot = Vec::new();
        let mut reported_ops_by_slot = Vec::new();
        let mut mem_by_slot = Vec::new();
        let mut stopped_seats = 0usize;
        for (seat_idx, (slot, source, label)) in slots.iter().enumerate() {
            let ops = last_ops.get(*slot).copied().unwrap_or(0);
            let mem_bytes = mem.get(*slot).copied().unwrap_or(0);
            let reason = statuses.iter().find(|(s, _)| s == source).and_then(|(_, r)| r.clone());
            let stopped_now = reason.is_some();
            if !stopped_now { per_seat_ops[seat_idx].push(ops); }
            per_seat_mem_max[seat_idx] = per_seat_mem_max[seat_idx].max(mem_bytes);
            if stopped_now { stopped_seats += 1; }
            if let Some(reason) = reason.clone() {
                if per_seat_status[seat_idx].is_none() { per_seat_status[seat_idx] = Some(format!("frame {frame}: {reason}")); }
            }
            actual_fuel_by_slot.push(if stopped_now { serde_json::Value::Null } else { serde_json::json!(ops) });
            reported_ops_by_slot.push(ops);
            mem_by_slot.push(mem_bytes);
            let _ = label;
        }
        per_frame.push(serde_json::json!({"frame": frame, "wall_ms": wall, "actual_fuel_ops": actual_fuel_by_slot, "host_reported_last_frame_ops": reported_ops_by_slot, "memory_bytes": mem_by_slot, "stopped_seats": stopped_seats}));
        if stopped_seats >= slots.len() && !slots.is_empty() { break; }
    }
    let final_memory = scene.sim().ext_modules().memory_bytes();
    let mut final_census = Vec::new();
    for house in &houses {
        final_census.push(own_census(&scene, house).total);
    }
    let per_seat: Vec<serde_json::Value> = slots.iter().enumerate().map(|(idx, (slot, source, label))| {
        let samples = &per_seat_ops[idx];
        let final_mem = final_memory.get(*slot).copied().unwrap_or(0);
        let house = houses.get(idx).cloned().unwrap_or_default();
        let budget_stop = per_seat_status[idx].as_deref().is_some_and(|r| r.to_ascii_lowercase().contains("budget"));
        serde_json::json!({
            "seat": label, "slot": slot, "source": format!("{source:?}"), "house": house,
            "artifact": tier_meta, "frames_run": frames_run, "completed_frames": samples.len(),
            "ops": ops_json(samples, crate::sim::ext_modules::BOT_FRAME_BUDGET),
            "ops_scope": "completed on_frame frames only; trapped frame actual host fuel is null",
            "memory_bytes": {"initial": initial_memory.get(*slot).copied().unwrap_or(0), "high_water": per_seat_mem_max[idx], "final": final_mem, "hard_limit": Limits::BOT.memory_bytes, "within_hard_limit": per_seat_mem_max[idx] <= Limits::BOT.memory_bytes},
            "trap_or_stop": per_seat_status[idx],
            "budget_exhaustion": {"stopped_on_budget": budget_stop, "budget_exhaustion_count": usize::from(budget_stop)},
            "per_frame_actual_fuel_ops": samples,
        })
    }).collect();
    let result = serde_json::json!({
        "fixture": "real_wasm_retail_headless_multi_bot",
        "real_wasm": true, "synthetic": false,
        "artifact": tier_meta,
        "artifact_requested_sha256": meta["sha256"].clone(),
        "artifact_changed_during_run": tier_meta["sha256"] != meta["sha256"],
        "host": "VERA20K HeadlessScenario retail Battle (XMP03T4.MAP, seed 0x1269), multiple StandardPlayer Bot seats",
        "seats_requested": seats_requested,
        "seats_admitted": slots.len(),
        "seat_launch_limit": crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT,
        "own_target_per_bot": own_target,
        "houses": houses,
        "spawns": spawns,
        "own_at_start": initial_census,
        "own_final": final_census,
        "frames_requested": frames, "frames_run": frames_run,
        "frame_wall_ms": ms_json(&frame_ms),
        "per_seat": per_seat,
        "per_frame": per_frame,
        "validation": {
            "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
            "multi_seat_note": "Skirmish launch admits at most 7 AI seats + 1 human observer (8 player slots). This measures actual multi-Bot WASM frame time at feasible seat counts; it is not 1v119.",
        },
    });
    raw.push(format!("SKYLYN_SCALE multi-bot seats_requested={seats_requested} seats_admitted={} own_per_bot={own_target} frames_run={frames_run} frame_ms[p50={} p95={} p99={} max={}] per_seat_ops={:?}", slots.len(), result["frame_wall_ms"]["p50"], result["frame_wall_ms"]["p95"], result["frame_wall_ms"]["p99"], result["frame_wall_ms"]["max"], per_seat_ops.iter().map(|s| s.last().copied().unwrap_or(0)).collect::<Vec<_>>()));
    result
}
fn run_bot_tier(meta: &serde_json::Value, target_own: usize, frames: usize, budget_override: Option<u64>, raw: &mut Vec<String>) -> serde_json::Value {
    if target_own > max_host_own() {
        return skipped_host_tier("bot", meta, target_own, frames, max_host_own(), raw);
    }
    let artifact_path = meta["path"].as_str().map(PathBuf::from).unwrap_or_else(|| wasm_path("VERA20K_SKYLYN_BOT_WASM", "../skylyn-vera20k/adapters/vera20k-bot/target/wasm32-unknown-unknown/release/skylyn_bot.wasm"));
    let bytes = std::fs::read(&artifact_path).expect("scale bot wasm reads");
    let tier_meta = artifact_meta(&artifact_path, &bytes);
    let loaded = match bot_scene_with_wasm(&bytes) {
        Some(Ok(scene)) => scene,
        Some(Err(error)) => panic!("real bot scale scene loads: {error}"),
        None => panic!("retail RA2_DIR assets are required for the real bot scale fixture"),
    };
    let mut scene = loaded;
    let owner_name = house_name(&scene, house_index(&scene, "Computer1").expect("Computer1 house"))
        .unwrap_or_else(|| "Computer1".to_owned());
    let unit_pref = std::env::var("SKYLYN_SCALE_UNIT").unwrap_or_else(|_| "HTNK".to_owned());
    let spawn = spawn_own_objects(&mut scene, &owner_name, target_own, &unit_pref);
    let initial_census = own_census(&scene, &owner_name);
    let initial_money = house_money(&scene, &owner_name);
    let global_initial = scene.sim().entities().iter_sorted().filter(|(id, _)| scene.sim().entities().is_object_alive(*id)).count();
    let slot = find_bot_slot(&scene).expect("the real bot has a StandardPlayer slot");
    if let Some(budget) = budget_override {
        scene.runtime.simulation.ext_modules_mut().set_slot_frame_budget_for_test(slot, budget);
    }
    let slot_budget_before = scene.sim().ext_modules().slot_frame_budget_for_test(slot);
    raw.push(format!("SKYLYN_SCALE bot tier requested_own={target_own} spawned={} actual_own={} unit={:?} slot_budget_before={slot_budget_before} frames={frames}", spawn.spawned, spawn.final_total, spawn.unit_type));
    let mut observed_budgets: Vec<u64> = Vec::new();
    let mut trace = OpsTrace {
        samples: Vec::new(), memory_bytes_initial: 0, memory_bytes_max: 0, memory_bytes_final: 0,
        messages: 0, message_samples: Vec::new(), stopped: None, frame_ms: Vec::new(),
        per_frame: Vec::new(), log_scalars: BTreeMap::new(),
        last_message_samples: Vec::new(), debug_fuel_trace: Vec::new(),
    };
    trace.memory_bytes_initial = scene.sim().ext_modules().memory_bytes().get(slot).copied().unwrap_or(0);
    trace.memory_bytes_max = trace.memory_bytes_initial;
    let mut frames_run = 0usize;
    for frame in 1..=frames {
        let started = Instant::now();
        scene.tick();
        trace.frame_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        frames_run = frame;
        let (ops, mem, reason, help_count, observed_budget) = {
            let ex = scene.sim().ext_modules();
            let ops = ex.last_frame_ops().get(slot).copied().unwrap_or(0);
            let mem = ex.memory_bytes().get(slot).copied().unwrap_or(0);
            let reason = ex.status().into_iter().find(|(source, _)| *source == ModuleSource::Bot(1)).and_then(|(_, reason)| reason);
            let help_count = ex.bot_help().len();
            let observed_budget = ex.slot_frame_budget_for_test(slot);
            (ops, mem, reason, help_count, observed_budget)
        };
        observed_budgets.push(observed_budget);
        let stopped = reason.is_some();
        if !stopped { trace.samples.push(ops); }
        trace.memory_bytes_max = trace.memory_bytes_max.max(mem);
        let _ = help_count;
        let logs = scene.runtime.simulation.ext_modules_mut().take_log();
        let logs_this_frame = logs.len();
        trace.messages += logs_this_frame;
        for line in logs {
            collect_log_kv(&line, &mut trace.log_scalars);
            let formatted = format!("frame {frame}: {line}");
            if trace.message_samples.len() < 24 {
                trace.message_samples.push(formatted.clone());
                raw.push(format!("SKYLYN_SCALE bot message frame={frame}: {line}"));
            }
            if trace.last_message_samples.len() >= 60 { trace.last_message_samples.remove(0); }
            trace.last_message_samples.push(formatted);
            if let Some(rest) = line.split("dbg ").nth(1) {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                let parsed = if parts.first() == Some(&"fuel") && parts.len() >= 4 {
                    Some((parts[2], parts[1], parts[3]))
                } else if parts.len() >= 3 {
                    Some((parts[0], parts[1], parts[2]))
                } else { None };
                if let Some((stage, tick, fuel)) = parsed {
                    if let (Ok(tick), Ok(fuel)) = (tick.parse::<u32>(), fuel.parse::<u64>()) {
                        if trace.debug_fuel_trace.len() >= 160 { trace.debug_fuel_trace.remove(0); }
                        trace.debug_fuel_trace.push(serde_json::json!({"frame": frame, "stage": stage, "guest_tick": tick, "guest_fuel_remaining": fuel}));
                    }
                }
            }
        }
        trace.per_frame.push(serde_json::json!({
            "frame": frame,
            "actual_fuel_ops": if stopped { serde_json::Value::Null } else { serde_json::json!(ops) },
            "host_reported_last_frame_ops": ops,
            "trapped_frame_fuel_note": if stopped { serde_json::json!("actual host ops for the failed on_frame call are not committed to last_frame_ops (stale/default); guest_debug_fuel_trace shows guest-reported fuel remaining before the trap") } else { serde_json::Value::Null },
            "frame_budget": observed_budget,
            "remaining_after_on_frame": if stopped { serde_json::Value::Null } else { serde_json::json!(observed_budget.saturating_sub(ops)) },
            "memory_bytes": mem, "messages": logs_this_frame, "stopped": stopped,
        }));
        if let Some(reason) = reason {
            trace.stopped = Some((frame, reason));
            break;
        }
    }
    trace.memory_bytes_final = scene.sim().ext_modules().memory_bytes().get(slot).copied().unwrap_or(0);
    let effective_budget = observed_budgets.first().copied().unwrap_or(slot_budget_before);
    let budget_override_effective = budget_override.is_none_or(|budget| observed_budgets.iter().all(|&b| b == budget));
    let budget_override_status = match budget_override {
        None => "DEFAULT",
        Some(_) if budget_override_effective => "APPLIED",
        Some(_) => "NOT_SUPPORTED",
    };
    if let Some(budget) = budget_override {
        if budget_override_effective {
            raw.push(format!("SKYLYN_SCALE bot budget_override requested={budget} status=APPLIED observed_slot_budget={effective_budget}"));
        } else {
            raw.push(format!("SKYLYN_SCALE bot budget_override requested={budget} status=NOT_SUPPORTED observed_slot_budget={effective_budget} reason=run_ext_module_phase_impl resets slot.frame_budget from base_budget+seats*seat_budget each frame; ExtModulesSlotExt has no base_budget setter"));
        }
    }
    let slot_budget = effective_budget;
    let over_budget_frames = trace.samples.iter().filter(|&&ops| ops > slot_budget).count();
    let budget_stop = trace.stopped.as_ref().is_some_and(|(_, reason)| reason.to_ascii_lowercase().contains("budget"));
    let log_metric = |keys: &[&str]| -> serde_json::Value {
        kv_get(&trace.log_scalars, keys).map_or(serde_json::Value::Null, |v| serde_json::Value::String(v.clone()))
    };
    let m_units_processed = log_metric(&["units_processed", "processed", "own_processed"]);
    let m_units_decided = log_metric(&["units_decided", "decided"]);
    let m_units_queued = log_metric(&["units_queued", "queued", "orders_queued"]);
    let m_orders_submitted = log_metric(&["orders_submitted", "submitted", "orders"]);
    let m_unit_entries = log_metric(&["unit_entries", "entries"]);
    let m_queue_depth = log_metric(&["queue_depth", "depth", "backlog"]);
    let m_queue_wait = log_metric(&["queue_wait_frames", "wait_frames", "wait"]);
    let m_projection_ms = log_metric(&["projection_ms", "projection_update_ms", "projection_latency_ms"]);
    if trace.stopped.is_some() {
        for line in trace.last_message_samples.iter().rev().take(24).rev() {
            raw.push(format!("SKYLYN_SCALE bot tail message {line}"));
        }
    }
    let final_census = own_census(&scene, &owner_name);
    let final_money = house_money(&scene, &owner_name);
    let global_final = scene.sim().entities().iter_sorted().filter(|(id, _)| scene.sim().entities().is_object_alive(*id)).count();
    let new_objects: Vec<u64> = final_census.ids.difference(&initial_census.ids).copied().collect();
    let missing_objects: Vec<u64> = initial_census.ids.difference(&final_census.ids).copied().collect();
    let mut result = serde_json::json!({
        "fixture": "real_wasm_retail_headless_bot",
        "real_wasm": true,
        "synthetic": false,
        "artifact": tier_meta,
        "artifact_requested_sha256": meta["sha256"].clone(),
        "artifact_changed_during_run": tier_meta["sha256"] != meta["sha256"],
        "host": "VERA20K HeadlessScenario retail Battle (XMP03T4.MAP, seed 0x1269), StandardPlayer Bot seat Computer1",
        "seat": "Bot(1) / Computer1",
        "slot": slot,
        "slot_budget": slot_budget,
        "slot_budget_requested": budget_override.unwrap_or(slot_budget_before),
        "budget_override_for_test": budget_override,
        "budget_override_effective": budget_override_effective,
        "budget_override_status": budget_override_status,
        "budget_override_note": "set_slot_frame_budget_for_test changes slot.frame_budget, but run_ext_module_phase_impl resets it from base_budget+seats*seat_budget before modules run each frame; when NOT_SUPPORTED the only valid reading is the observed slot_budget, not the requested budget",
        "observed_frame_budgets": serde_json::json!({"min": observed_budgets.iter().min().copied().unwrap_or(0), "max": observed_budgets.iter().max().copied().unwrap_or(0), "samples": observed_budgets.len()}),
        "frames_requested": frames,
        "frames_run": frames_run,
        "ops": ops_json(&trace.samples, slot_budget),
        "ops_scope": "completed on_frame frames only; trapped frame actual host fuel is null because Host last_frame_ops is not committed when on_frame fails",
        "completed_frames": trace.samples.len(),
        "stopped_frames": frames_run.saturating_sub(trace.samples.len()),
    });
    result["memory_bytes"] = serde_json::json!({
        "initial": trace.memory_bytes_initial,
        "high_water": trace.memory_bytes_max,
        "final": trace.memory_bytes_final,
        "hard_limit": Limits::BOT.memory_bytes,
        "within_hard_limit": trace.memory_bytes_max <= Limits::BOT.memory_bytes,
    });
    result["trap_or_stop"] = trace.stopped.as_ref().map_or(serde_json::Value::Null, |(frame, reason)| serde_json::json!({"frame": frame, "reason": reason}));
    result["messages"] = serde_json::json!({"count": trace.messages, "samples": trace.message_samples, "last_samples": trace.last_message_samples.clone(), "guest_debug_fuel_trace": trace.debug_fuel_trace.clone(), "guest_debug_fuel_note": "guest-reported remaining fuel from SkyLyn dbg lines when the guest emits them; useful before a trap because failed-frame Host ops are not committed"});
    result["orders"] = serde_json::json!({"observed": null, "note": "Bot StandardPlayer order_at queue has no public per-frame count/readback on ExtModules; logs + own-house effects are recorded"});
    result["scheduler_metrics"] = serde_json::json!({
        "units_processed": m_units_processed,
        "units_decided": m_units_decided,
        "units_queued": m_units_queued,
        "orders_submitted": m_orders_submitted,
        "unit_entries": m_unit_entries,
        "queue_depth": m_queue_depth,
        "queue_wait_frames": m_queue_wait,
        "projection_update_latency_ms": m_projection_ms,
        "guest_log_scalars_latest": trace.log_scalars.clone(),
        "reason_if_null": "Bot/Host public APIs expose per-frame fuel, memory, status and guest log scalars; internal scheduler counters are only available if SkyLyn logs them as key=value (captured in guest_log_scalars_latest)",
    });
    result["budget_exhaustion"] = serde_json::json!({
        "stopped_on_budget": budget_stop,
        "frames_over_budget": over_budget_frames,
        "budget_exhaustion_count": usize::from(budget_stop),
    });
    result["per_frame"] = serde_json::json!(trace.per_frame);
    result["objects"] = serde_json::json!({
        "requested_own": target_own,
        "requested_own_reached": spawn.final_total >= target_own,
        "spawn": {"initial_before": spawn.initial_before, "spawned": spawn.spawned, "final_total": spawn.final_total, "unit_type": spawn.unit_type, "attempts": spawn.attempts, "capacity_limited": spawn.capacity_limited},
        "own_initial": {"total": initial_census.total, "units": initial_census.units, "structures": initial_census.structures, "by_type": initial_census.by_type},
        "own_final": {"total": final_census.total, "units": final_census.units, "structures": final_census.structures, "by_type": final_census.by_type},
        "new_object_count": new_objects.len(),
        "missing_object_count": missing_objects.len(),
        "global_initial": global_initial,
        "global_final": global_final,
        "map_cells_scanned_max": {"width": scene.sim().resolved_terrain().map_or(0, |t| t.width()), "height": scene.sim().resolved_terrain().map_or(0, |t| t.height())},
    });
    result["effects"] = serde_json::json!({
        "money_initial": initial_money,
        "money_final": final_money,
        "money_delta": final_money - initial_money,
        "own_count_delta": final_census.total as isize - initial_census.total as isize,
        "structures_delta": final_census.structures as isize - initial_census.structures as isize,
        "units_delta": final_census.units as isize - initial_census.units as isize,
    });
    result["frame_wall_ms"] = ms_json(&trace.frame_ms);
    result["validation"] = serde_json::json!({
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        "synthetic_20k": "not_applicable_to_this_host_fixture; distinguished from real gameplay",
        "coverage_note": if spawn.capacity_limited { "spawn capacity limited by retail map/occupied cells; requested count not fully represented" } else { "requested own object count represented" },
    });
    result["executed"] = serde_json::json!(true);
    result["status"] = serde_json::json!(if spawn.capacity_limited { "COVERAGE_LIMITED" } else { "EXECUTED" });
    raw.push(format!("SKYLYN_SCALE bot tier result requested_own={target_own} actual_own={} frames_run={frames_run} effective_budget={slot_budget} budget_override_status={budget_override_status} ops_p50={} ops_p95={} ops_p99={} ops_max={} memory_high_water={} trap_or_stop={:?}", spawn.final_total, result["ops"]["p50"], result["ops"]["p95"], result["ops"]["p99"], result["ops"]["max"], trace.memory_bytes_max, trace.stopped.as_ref().map(|(_, r)| r)));
    result
}
// ---------------------------------------------------------------------------
// Real Copilot ClientModule metered stress harness (retail HeadlessScenario).
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct HotkeyReg { name: String, chord: String }

struct SentOrder {
    frame: u32,
    kind: i32,
    target: i64,
    value: i64,
    house_wide: bool,
    units: Vec<u64>,
    description: String,
    scheduled: bool,
}

struct QueuedOrder {
    commands: Vec<Command>,
    description: String,
    kind: i32,
    target: i64,
    value: i64,
    house_wide: bool,
    units: Vec<u64>,
}

struct ScaleCopilotHost {
    scene: HeadlessScenario,
    viewer_index: usize,
    viewer_house: i64,
    owner_name: String,
    automation_allowed: bool,
    cursor: Option<(u16, u16)>,
    selected: Vec<u64>,
    control_groups: Vec<(u64, i32)>,
    hotkeys: Vec<HotkeyReg>,
    storage: BTreeMap<String, Vec<u8>>,
    logs: Vec<String>,
    messages: Vec<String>,
    events: Vec<ClientEvent>,
    queued: Vec<QueuedOrder>,
    unit_orders: HashMap<u64, u32>,
    house_orders: VecDeque<u32>,
    sent_orders: Vec<SentOrder>,
    refused_orders: Vec<String>,
    host_calls: BTreeMap<String, usize>,
    total_calls: usize,
}

const SCALE_RATE_WINDOW: u32 = 15;
const SCALE_HOUSE_ORDERS_PER_WINDOW: usize = 4;

impl ScaleCopilotHost {
    fn new(scene: HeadlessScenario) -> Self {
        let viewer_index = scene.sim().houses().order().iter()
            .position(|id| scene.sim().houses()[id].is_human())
            .expect("the scale battle has a human player");
        let viewer_house = house_ref(viewer_index);
        let owner_name = {
            let sim = scene.sim();
            let id = sim.houses().order()[viewer_index];
            sim.interner().resolve(id).to_owned()
        };
        let mut host = Self {
            scene, viewer_index, viewer_house, owner_name,
            automation_allowed: true, cursor: None, selected: Vec::new(),
            control_groups: Vec::new(), hotkeys: Vec::new(), storage: BTreeMap::new(),
            logs: Vec::new(), messages: Vec::new(), events: Vec::new(), queued: Vec::new(),
            unit_orders: HashMap::new(), house_orders: VecDeque::new(), sent_orders: Vec::new(),
            refused_orders: Vec::new(), host_calls: BTreeMap::new(), total_calls: 0,
        };
        host.scene.runtime.simulation.ext_modules_mut().set_automation_allowed_for_test(true);
        host.scene.runtime.simulation.set_client_event_forwarding(true);
        host
    }

    fn view(&self) -> ClientView<'_> {
        ClientView {
            runtime: &self.scene.runtime,
            viewer: Viewer { house: self.viewer_house, spectator: false, sees_whole_map: false },
            local: LocalFacts { selected: &self.selected, control_groups: &self.control_groups },
            source: Source::Player,
            rules_ini: None,
            rules_gate: None,
        }
    }

    fn client_frame(&self) -> i32 {
        self.scene.sim().session().binary_frame().saturating_sub(1) as i32
    }

    fn current_frame(&self) -> u32 { self.scene.sim().session().binary_frame() }

    fn count(&mut self, key: &str) {
        self.total_calls = self.total_calls.saturating_add(1);
        *self.host_calls.entry(key.to_owned()).or_default() += 1;
    }

    fn hotkey_id(&self, name: &str) -> Option<i32> {
        self.hotkeys.iter().position(|h| h.name.eq_ignore_ascii_case(name)).and_then(|i| i32::try_from(i).ok())
    }

    fn press_hotkey(&mut self, name: &str) -> Option<i32> {
        let id = self.hotkey_id(name)?;
        self.events.push(ClientEvent {
            kind: client_event::HOTKEY, source: Source::Mod, reference: 0, id, value: 0, data: Vec::new(),
        });
        Some(id)
    }

    fn collect_outbox(&mut self) {
        // The real Host's client outbox carries SimEvent/Notify feedback. For
        // pure meter stress we drain it without player-takeover tagging; this
        // intentionally does not model player input and is recorded as such.
        let _ = self.scene.runtime.simulation.take_client_outbox();
    }

    fn prune_house_window(&mut self, now: u32) {
        if self.house_orders.back().is_some_and(|last| *last > now) { self.house_orders.clear(); }
        while self.house_orders.front().is_some_and(|first| now - *first >= SCALE_RATE_WINDOW) {
            self.house_orders.pop_front();
        }
    }

    fn order_allowed(&mut self, now: u32, house_wide: bool, units: &[u64]) -> bool {
        self.unit_orders.retain(|_, frame| *frame <= now && now - *frame < SCALE_RATE_WINDOW);
        self.prune_house_window(now);
        if house_wide {
            self.house_orders.len() < SCALE_HOUSE_ORDERS_PER_WINDOW
        } else {
            units.iter().all(|unit| !self.unit_orders.contains_key(unit))
        }
    }

    fn record_order(&mut self, now: u32, house_wide: bool, units: &[u64]) {
        if house_wide { self.house_orders.push_back(now); }
        for &unit in units { self.unit_orders.insert(unit, now); }
    }

    fn schedule_command(&mut self, payload: Command) -> Option<()> {
        let owner_name = self.owner_name.clone();
        let runtime = &mut self.scene.runtime;
        let rules = &runtime.resources.rules;
        let sim = &mut runtime.simulation;
        if !sim.can_issue_local_command(&payload, rules) { return None; }
        let owner_id = sim.interner().get(&owner_name)?;
        let record = match &payload {
            Command::QueueProduction { type_id } => Some(sim.encode_production_record(owner_id, ProductionEvent::Produce, *type_id, rules)?),
            Command::CancelProductionByType { type_id, all } => Some(sim.encode_production_record(owner_id, if *all { ProductionEvent::AbandonAll } else { ProductionEvent::Abandon }, *type_id, rules)?),
            Command::PlaceReadyBuilding { type_id, rx, ry } => Some(sim.encode_place_building_record(owner_id, *type_id, (*rx, *ry), rules)?),
            Command::ModuleMessage { source, data } => Some(sim.encode_module_message_record(owner_id, *source, data)?),
            Command::LaunchSuperWeapon { .. } | Command::BeginPaidSuperWeapon { .. } | Command::CompletePaidSuperWeapon { .. } | Command::CancelPaidSuperWeapon { .. } => Some(sim.encode_superweapon_record(owner_id, &payload, rules)?),
            _ => None,
        };
        let payload = record.map_or(payload, |record| Command::SynchronizedRecord { record });
        let execute_tick = sim.session().tick();
        let envelope = match &payload {
            Command::Move { .. } | Command::MoveToObject { .. } | Command::Attack { .. }
            | Command::ForceAttackCell { .. } | Command::AttackMove { .. } | Command::Guard { .. }
            | Command::DeployMcv { .. } | Command::ToggleInfantryDeploy { .. } | Command::UnloadPassengers { .. }
            | Command::PlantC4 { .. } | Command::CaptureBuilding { .. } | Command::MegaMission { .. } => {
                let record = sim.encode_megamission_record(owner_id, &payload)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::SellBuilding { .. } | Command::TogglePrimaryFactory { .. } | Command::EjectBunker { .. } => {
                let record = sim.encode_object_action_record(owner_id, &payload)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::Stop { .. } => {
                let Command::Stop { entity_id } = payload else { unreachable!() };
                let record = sim.encode_stop_record(owner_id, entity_id)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            Command::ToggleRepair { .. } => {
                let Command::ToggleRepair { entity_id } = payload else { unreachable!() };
                let record = sim.encode_repair_record(owner_id, entity_id)?;
                CommandEnvelope::synchronized(record, execute_tick)
            }
            _ => CommandEnvelope::new(owner_id, execute_tick, payload.clone()),
        };
        sim.issue_local_command(envelope).then_some(())
    }

    fn apply_queued(&mut self) {
        let queued = std::mem::take(&mut self.queued);
        for action in queued {
            let frame = self.current_frame();
            let mut any = false;
            for command in action.commands {
                if self.schedule_command(command).is_some() { any = true; }
            }
            self.sent_orders.push(SentOrder {
                frame, kind: action.kind, target: action.target, value: action.value,
                house_wide: action.house_wide, units: action.units, description: action.description, scheduled: any,
            });
        }
    }
}

fn rules_keepalive_module() -> Vec<u8> {
    wat::parse_str("(module (memory (export \"memory\") 1) (func (export \"on_frame\")))")
        .expect("keepalive rules module parses")
}

fn retail_copilot_scenario() -> Option<HeadlessScenario> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    Some(
        crate::headless_scenario::load_with_mod_module(
            &retail, MAP, SEED, session_with_computer(), &rules_keepalive_module(),
        ).expect("retail scenario loads with the rules keepalive module"),
    )
}

impl ClientHost for ScaleCopilotHost {
    fn frame(&mut self) -> i32 { self.client_frame() }
    fn log(&mut self, line: &str) { self.logs.push(line.to_owned()); }
    fn has_kind(&mut self, table: i32, id: i32) -> bool {
        self.count("has_kind");
        let view = self.view();
        client_reads::has_kind(&view, table, id)
    }
    fn lookup(&mut self, kind: i32, name: &str) -> Result<(i32, Status), Invalid> {
        self.count("lookup");
        if kind == NAME_HOTKEY {
            return Ok(match self.hotkey_id(name) { Some(id) => (id, Status::Ok), None => (-1, Status::NotFound) });
        }
        if kind == NAME_NOTIFY {
            return Ok(match super::notify_id(self.scene.sim(), name) { Some(id) => (id, Status::Ok), None => (-1, Status::NotFound) });
        }
        let view = self.view();
        client_reads::lookup(&view, kind, name)
    }
    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
        self.count("name_of");
        let view = self.view();
        client_reads::name_of(&view, kind, id)
    }
    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        let kind = reference >> 48;
        let payload = reference & ((1 << 48) - 1);
        self.count("get");
        if kind == REF_KIND_CLIENT_GLOBAL {
            let name = vera20k_wasm_ext::property_name(prop).unwrap_or("");
            return Ok(match (payload, name) {
                (CLIENT_SETTINGS, "Viewer") => (self.viewer_house, Status::Ok),
                (CLIENT_SETTINGS, "IsSpectator") => (0, Status::Ok),
                (CLIENT_CURSOR, "Cell") | (CLIENT_CAMERA, "Cell") => (self.cursor.map_or(0, |(x, y)| super::client_cell_ref(x, y)), Status::Ok),
                (CLIENT_CURSOR, "X") | (CLIENT_CURSOR, "Y") => (0, Status::Ok),
                _ => (0, Status::Unsupported),
            });
        }
        let view = self.view();
        client_reads::get(&view, reference, prop)
    }
    fn find(&mut self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid> {
        self.count("find");
        let view = self.view();
        client_reads::find(&view, query, cap)
    }
    fn var_get(&mut self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        self.count("var_get");
        let view = self.view();
        client_reads::var_get(&view, scope, var)
    }
    fn set(&mut self, _reference: i64, _prop: i32, _value: i64) -> Result<Status, Invalid> { self.count("set"); Ok(Status::Refused) }
    fn set_bytes(&mut self, _reference: i64, _prop: i32, _bytes: &[u8]) -> Result<Status, Invalid> { self.count("set_bytes"); Ok(Status::Refused) }
    fn node_create(&mut self, _kind: i32, _parent: i64, _init: &[NodeInit]) -> Result<(i64, Status), Invalid> { self.count("node_create"); Ok((0, Status::Unsupported)) }
    fn node_remove(&mut self, _node: i64) -> Result<Status, Invalid> { self.count("node_remove"); Ok(Status::Unsupported) }
    fn node_find(&mut self, _name: &str) -> Result<(i64, Status), Invalid> { self.count("node_find"); Ok((0, Status::NotFound)) }
    fn action(&mut self, kind: i32, _target: i64, _params: &ActionParams, text: &str, extra: &[u8]) -> Result<Status, Invalid> {
        self.count("action");
        match kind {
            client::client_action::SHOW_MESSAGE => {
                if text.is_empty() { return Ok(Status::Refused); }
                self.messages.push(text.to_owned());
                Ok(Status::Ok)
            }
            client::client_action::REGISTER_HOTKEY => {
                let chord = std::str::from_utf8(extra).map_err(|_| Invalid("RegisterHotkey: chord not UTF-8".into()))?;
                if text.is_empty() || text.len() > 64 { return Err(Invalid("RegisterHotkey: bad name".into())); }
                if let Some(existing) = self.hotkeys.iter_mut().find(|h| h.name.eq_ignore_ascii_case(text)) {
                    existing.chord = chord.to_owned();
                } else {
                    self.hotkeys.push(HotkeyReg { name: text.to_owned(), chord: chord.to_owned() });
                }
                Ok(Status::Ok)
            }
            client::client_action::CENTER_CAMERA | client::client_action::JUMP_CAMERA | client::client_action::SELECT | client::client_action::FLASH_OBJECT => Ok(Status::Ok),
            _ => Ok(Status::Unsupported),
        }
    }
    fn send_order(&mut self, order: &Order) -> Result<Status, Invalid> {
        self.count("send_order");
        if !self.automation_allowed { return Ok(Status::Refused); }
        if self.scene.sim().session().input_locked() { return Ok(Status::Refused); }
        let (checked, target_unseen, commands) = {
            let sim = &self.scene.runtime.simulation;
            let rules = &self.scene.runtime.resources.rules;
            let view = self.view();
            let checked = match check_client_order(sim.entities(), sim.session(), sim.houses(), rules, self.viewer_house, order)? {
                Ok(checked) => checked,
                Err(status) => { self.refused_orders.push(format!("status {status:?}")); return Ok(status); },
            };
            let target_unseen = checked.target_object().is_some() && !client_reads::sees_object(&view, order.target);
            let commands = if target_unseen { None } else { checked.commands(sim, rules) };
            (checked, target_unseen, commands)
        };
        if target_unseen { return Ok(Status::Gone); }
        let Some(commands) = commands else { return Ok(Status::NotFound); };
        let house_wide = checked.house_wide();
        let units = checked.units().to_vec();
        let now = self.scene.sim().session().binary_frame();
        if !self.order_allowed(now, house_wide, &units) {
            self.refused_orders.push("rate-window".into());
            return Ok(Status::Refused);
        }
        self.record_order(now, house_wide, &units);
        self.queued.push(QueuedOrder {
            commands,
            description: format!("kind={} target={:#x} value={:#x} units={:?}", order.kind, order.target, order.value, order.units),
            kind: order.kind, target: order.target, value: order.value, house_wide, units,
        });
        Ok(Status::Ok)
    }
    fn send_message(&mut self, _data: &[u8]) -> Result<Status, Invalid> { self.count("send_message"); Ok(Status::Refused) }
    fn storage_read(&mut self, key: &str) -> Result<(Option<Vec<u8>>, Status), Invalid> {
        self.count("storage_read");
        Ok(match self.storage.get(key) { Some(value) => (Some(value.clone()), Status::Ok), None => (None, Status::NotFound) })
    }
    fn storage_write(&mut self, key: &str, data: &[u8]) -> Result<Status, Invalid> {
        self.count("storage_write");
        if data.is_empty() { self.storage.remove(key); } else { self.storage.insert(key.to_owned(), data.to_vec()); }
        Ok(Status::Ok)
    }
    fn status_template(&mut self, _text: &str) -> Result<Status, Invalid> { self.count("status_template"); Ok(Status::Unsupported) }
    fn rules_get(&mut self, section: &str, key: &str) -> Result<(Option<String>, Status), Invalid> {
        self.count("rules_get");
        let view = self.view();
        client_reads::rules_get(&view, section, key)
    }
}
fn env_counts(name: &str, default: &[usize]) -> Vec<usize> {
    match std::env::var(name) {
        Ok(v) => v.split(',').filter_map(|part| part.trim().parse::<usize>().ok()).collect(),
        Err(_) => default.to_vec(),
    }
}

fn run_copilot_tier(_meta: &serde_json::Value, target_own: usize, frames: usize, budget_override: Option<u64>, hotkey_pref: &str, raw: &mut Vec<String>) -> serde_json::Value {
    if target_own > max_host_own() {
        return skipped_host_tier("copilot", _meta, target_own, frames, max_host_own(), raw);
    }
    let path = wasm_path("VERA20K_TEST_COPILOT_WASM", "../skylyn-vera20k/adapters/vera20k-copilot/target/wasm32-unknown-unknown/release/skylyn_ra2_copilot.wasm");
    let bytes = std::fs::read(&path).expect("scale Copilot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let _ = meta;
    let mut scene = match retail_copilot_scenario() {
        Some(scene) => scene,
        None => panic!("retail RA2_DIR assets are required for the real Copilot scale fixture"),
    };
    let viewer_index = scene.sim().houses().order().iter()
        .position(|id| scene.sim().houses()[id].is_human())
        .expect("human viewer house");
    let owner_name = house_name(&scene, viewer_index).expect("human house name");
    let preferred = std::env::var("SKYLYN_SCALE_UNIT").unwrap_or_else(|_| "HTNK".to_owned());
    let spawn = spawn_own_objects(&mut scene, &owner_name, target_own, &preferred);
    let initial_census = own_census(&scene, &owner_name);
    let initial_money = house_money(&scene, &owner_name);
    let global_initial = scene.sim().entities().iter_sorted().filter(|(id, _)| scene.sim().entities().is_object_alive(*id)).count();
    let budget = budget_override.unwrap_or(CLIENT_FRAME_BUDGET);
    let mut module = ClientModule::load(&bytes, Limits::PLAYER, budget).expect("real Copilot wasm loads");
    for export in ["client_on_start", "client_on_events", "client_on_render"] {
        assert!(module.has_export(export), "Copilot exports {export}");
    }
    let mut host = ScaleCopilotHost::new(scene);
    let mut fault: Option<serde_json::Value> = module.init(&mut host).err().map(|f| serde_json::json!({"frame": 0, "phase": "client_init", "fault": f.to_string()}));
    raw.push(format!("SKYLYN_SCALE copilot tier requested_own={target_own} spawned={} actual_own={} unit={:?} budget={budget} frames={frames} init_fault={:?}", spawn.spawned, spawn.final_total, spawn.unit_type, fault));
    let mut frame_ms: Vec<f64> = Vec::new();
    let mut host_calls_per_frame: Vec<u64> = Vec::new();
    let mut per_frame: Vec<serde_json::Value> = Vec::new();
    let mut queued_peak = 0usize;
    let mut orders_queued_total = 0usize;
    let mut frames_run = 0usize;
    let mut started = false;
    let mut hotkey_fired: Option<String> = None;
    for frame in 1..=frames {
        if fault.is_some() { break; }
        let started_at = Instant::now();
        let calls_before = host.total_calls;
        let orders_before = host.sent_orders.len();
        let messages_before = host.messages.len();
        host.scene.tick();
        host.collect_outbox();
        frames_run = frame;
        if !started {
            started = true;
            if let Err(f) = module.start(&mut host) {
                let wall = started_at.elapsed().as_secs_f64() * 1000.0;
                fault = Some(serde_json::json!({"frame": frame, "phase": "client_on_start", "fault": f.to_string()}));
                frame_ms.push(wall);
                host_calls_per_frame.push((host.total_calls - calls_before) as u64);
                per_frame.push(serde_json::json!({"frame": frame, "wall_ms": wall, "host_calls": host.total_calls - calls_before, "orders_submitted": 0, "unit_entries": 0, "messages": host.messages.len() - messages_before, "fault": "client_on_start"}));
                break;
            }
            let registered: Vec<String> = host.hotkeys.iter().map(|h| h.name.clone()).collect();
            let mut candidates: Vec<String> = std::iter::once(hotkey_pref.to_owned())
                .chain(["SkyLynOpening", "SkyLynFront", "SkyLynEconomy", "SkyLynReinforce", "SkyLynMoveProbe"].into_iter().map(str::to_owned))
                .collect();
            candidates.dedup();
            for name in candidates {
                if host.press_hotkey(&name).is_some() { hotkey_fired = Some(name); break; }
            }
            raw.push(format!("SKYLYN_SCALE copilot hotkeys={registered:?} fired={hotkey_fired:?}"));
        }
        module.begin_frame();
        let events = std::mem::take(&mut host.events);
        if !events.is_empty() {
            if let Err(f) = module.events(&mut host, &events) {
                let wall = started_at.elapsed().as_secs_f64() * 1000.0;
                fault = Some(serde_json::json!({"frame": frame, "phase": "client_on_events", "fault": f.to_string()}));
                frame_ms.push(wall);
                host_calls_per_frame.push((host.total_calls - calls_before) as u64);
                per_frame.push(serde_json::json!({"frame": frame, "wall_ms": wall, "host_calls": host.total_calls - calls_before, "orders_submitted": host.sent_orders.len() - orders_before, "unit_entries": 0, "messages": host.messages.len() - messages_before, "fault": "client_on_events"}));
                break;
            }
        }
        if let Err(f) = module.render(&mut host, 0.016, 0.0) {
            let wall = started_at.elapsed().as_secs_f64() * 1000.0;
            let new_orders = &host.sent_orders[orders_before.min(host.sent_orders.len())..];
            let unit_entries: usize = new_orders.iter().map(|o| o.units.len()).sum();
            let new_order_count = new_orders.len();
            let queued_after_render = host.queued.len();
            let events_pending = !host.events.is_empty();
            fault = Some(serde_json::json!({"frame": frame, "phase": "client_on_render", "fault": f.to_string(), "hotkey_fired": hotkey_fired}));
            frame_ms.push(wall);
            host_calls_per_frame.push((host.total_calls - calls_before) as u64);
            per_frame.push(serde_json::json!({"frame": frame, "wall_ms": wall, "host_calls": host.total_calls - calls_before, "orders_submitted": new_order_count, "unit_entries": unit_entries, "queue_depth_at_render_end": queued_after_render, "messages": host.messages.len() - messages_before, "fault": "client_on_render", "events_pending": events_pending}));
            break;
        }
        let queued_after_render = host.queued.len();
        host.apply_queued();
        let wall = started_at.elapsed().as_secs_f64() * 1000.0;
        frame_ms.push(wall);
        host_calls_per_frame.push((host.total_calls - calls_before) as u64);
        let new_orders = &host.sent_orders[orders_before.min(host.sent_orders.len())..];
        let new_order_count = new_orders.len();
        let unit_entries: usize = new_orders.iter().map(|o| o.units.len()).sum();
        let scheduled_new = new_orders.iter().filter(|o| o.scheduled).count();
        queued_peak = queued_peak.max(queued_after_render);
        orders_queued_total += queued_after_render;
        per_frame.push(serde_json::json!({
            "frame": frame, "wall_ms": wall, "host_calls": host.total_calls - calls_before,
            "orders_submitted": new_order_count, "orders_scheduled": scheduled_new, "unit_entries": unit_entries,
            "queue_depth_at_render_end": queued_after_render, "queue_depth_after_apply": host.queued.len(),
            "messages": host.messages.len() - messages_before,
            "guest_ops": null, "guest_memory_bytes": null,
        }));
        if host.messages.len() > 1000 { host.messages.truncate(1000); }
        if host.logs.len() > 2000 { host.logs.truncate(2000); }
    }
    let final_census = own_census(&host.scene, &owner_name);
    let final_money = house_money(&host.scene, &owner_name);
    let global_final = host.scene.sim().entities().iter_sorted().filter(|(id, _)| host.scene.sim().entities().is_object_alive(*id)).count();
    let new_objects: Vec<u64> = final_census.ids.difference(&initial_census.ids).copied().collect();
    let missing_objects: Vec<u64> = initial_census.ids.difference(&final_census.ids).copied().collect();
    let messages_count = host.messages.len();
    let message_samples: Vec<String> = host.messages.iter().take(24).cloned().collect();
    let logs_count = host.logs.len();
    let log_samples: Vec<String> = host.logs.iter().rev().take(16).cloned().collect();
    let hotkeys: Vec<serde_json::Value> = host.hotkeys.iter().map(|h| serde_json::json!({"name": h.name, "chord": h.chord})).collect();
    let unit_entries_total: usize = host.sent_orders.iter().map(|o| o.units.len()).sum();
    let scheduled_orders: usize = host.sent_orders.iter().filter(|o| o.scheduled).count();
    let fault_text = fault.as_ref().and_then(|value| value["fault"].as_str()).unwrap_or("").to_ascii_lowercase();
    let budget_exhausted = fault_text.contains("budget");
    let sent_orders: Vec<serde_json::Value> = host.sent_orders.iter().take(64).map(|o| serde_json::json!({
        "frame": o.frame, "kind": o.kind, "target": o.target, "value": o.value,
        "units": o.units, "house_wide": o.house_wide, "scheduled": o.scheduled, "description": o.description,
    })).collect();
    let mut result = serde_json::json!({
        "fixture": "real_wasm_retail_headless_copilot",
        "real_wasm": true,
        "synthetic": false,
        "artifact": meta,
        "artifact_requested_sha256": _meta["sha256"].clone(),
        "artifact_changed_during_run": meta["sha256"] != _meta["sha256"],
        "host": "VERA20K HeadlessScenario retail Battle (XMP03T4.MAP, seed 0x1269) + test-support ClientHost mirroring FrameHost/local routing",
        "viewer_house": owner_name,
        "slot_budget": budget,
        "budget_override_for_test": budget_override,
        "frames_requested": frames,
        "frames_run": frames_run,
        "ops": {"observed": null, "reason": "ClientModule does not expose public per-render-frame guest meter usage (frame_budget/last ops); real 500K meter is enforced internally"},
        "memory_bytes": {"observed": null, "reason": "ClientModule has no public linear-memory size/high-water accessor; Limits::PLAYER=32MiB is enforced by the runtime"},
        "fault": fault,
        "hotkeys": hotkeys,
        "hotkey_fired": hotkey_fired,
        "messages": {"count": messages_count, "samples": message_samples},
        "logs": {"count": logs_count, "samples_reversed": log_samples},
        "orders": {"sent_count": host.sent_orders.len(), "scheduled_count": scheduled_orders, "unit_entries_total": unit_entries_total, "refused_count": host.refused_orders.len(), "refused_sessions": host.refused_orders.iter().take(16).collect::<Vec<_>>(), "samples": sent_orders, "note": "orders are recorded at the real ClientHost::send_order boundary and scheduled through the Host command stream"},
        "scheduler_metrics": {
            "units_processed": null,
            "units_decided": null,
            "units_queued": orders_queued_total,
            "orders_submitted": host.sent_orders.len(),
            "unit_entries": unit_entries_total,
            "queue_depth_peak": queued_peak,
            "queue_wait_frames": null,
            "projection_update_latency_ms": null,
            "reason_if_null": "ClientHost boundary exposes sends/refusals/host calls; guest-side units processed/decided, queue wait frames and projection update latency need a SkyLyn diagnostic log or Host accessor not present in this fixture; per-frame host_calls is the projection/read proxy",
        },
        "budget_exhaustion": {
            "fault_is_budget": budget_exhausted,
            "fault_count": usize::from(fault.is_some()),
            "budget_exhaustion_count": usize::from(budget_exhausted),
        },
        "per_frame": per_frame,
        "host_calls_per_frame": ops_json(&host_calls_per_frame, u64::MAX),
        "host_calls_total": host.total_calls,
        "host_calls_by_kind": host.host_calls,
        "objects": {
            "requested_own": target_own,
            "requested_own_reached": spawn.final_total >= target_own,
            "spawn": {"initial_before": spawn.initial_before, "spawned": spawn.spawned, "final_total": spawn.final_total, "unit_type": spawn.unit_type, "attempts": spawn.attempts, "capacity_limited": spawn.capacity_limited},
            "own_initial": {"total": initial_census.total, "units": initial_census.units, "structures": initial_census.structures, "by_type": initial_census.by_type},
            "own_final": {"total": final_census.total, "units": final_census.units, "structures": final_census.structures, "by_type": final_census.by_type},
            "new_object_count": new_objects.len(),
            "missing_object_count": missing_objects.len(),
            "global_initial": global_initial,
            "global_final": global_final,
        },
        "effects": {
            "money_initial": initial_money,
            "money_final": final_money,
            "money_delta": final_money - initial_money,
            "own_count_delta": final_census.total as isize - initial_census.total as isize,
            "structures_delta": final_census.structures as isize - initial_census.structures as isize,
            "units_delta": final_census.units as isize - initial_census.units as isize,
        },
        "frame_wall_ms": ms_json(&frame_ms),
        "validation": {
            "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
            "synthetic_20k": "not_applicable_to_this_host_fixture; distinguished from real gameplay",
            "coverage_note": if spawn.capacity_limited { "spawn capacity limited by retail map/occupied cells; requested count not fully represented" } else { "requested own object count represented" },
            "player_input_note": "client outbox SimEvents are drained without player-takeover tagging; this is meter/scale stress, not a player-input acceptance test",
        },
    });
    result["executed"] = serde_json::json!(true);
    result["status"] = serde_json::json!(if spawn.capacity_limited { "COVERAGE_LIMITED" } else { "EXECUTED" });
    raw.push(format!("SKYLYN_SCALE copilot tier result requested_own={target_own} actual_own={} frames_run={frames_run} orders={} messages={} fault={:?} host_calls={}", spawn.final_total, host.sent_orders.len(), messages_count, fault, host.total_calls));
    result
}

#[test]
#[ignore = "requires RA2_DIR and rebuilt SkyLyn Bot/Copilot WASM artifacts"]
fn skylyn_scale_bot_metered_stress() {
    if crate::rules::retail_ini_fixture::retail_assets().is_none() {
        if std::env::var_os("VERA20K_REQUIRE_RETAIL_ASSETS").is_some() { panic!("real bot scale fixture requires RA2_DIR"); }
        eprintln!("SKIPPED: real bot scale fixture needs RA2_DIR; set VERA20K_REQUIRE_RETAIL_ASSETS=1 to require it");
        return;
    }
    let path = wasm_path("VERA20K_SKYLYN_BOT_WASM", "../skylyn-vera20k/adapters/vera20k-bot/target/wasm32-unknown-unknown/release/skylyn_bot.wasm");
    if !path.is_file() { eprintln!("SKIPPED: real bot wasm not found at {}", path.display()); return; }
    let bytes = std::fs::read(&path).expect("real bot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let counts = env_counts("SKYLYN_SCALE_COUNTS", &[17, 100, 1000, 5000, 10000, 20000]);
    let frames = env_usize("SKYLYN_SCALE_FRAMES", 30);
    let mut raw = Vec::new();
    let mut tiers = Vec::new();
    let mut artifact_mismatch = false;
    for &target in &counts {
        let frames_for_tier = tier_frames(target, frames);
        let tier = run_bot_tier(&meta, target, frames_for_tier, None, &mut raw);
        let executed = tier["executed"].as_bool().unwrap_or(true);
        if executed {
            assert!(tier["frames_run"].as_u64().unwrap_or(0) >= 1, "bot tier {target} must execute at least one frame");
            let total_ops = tier["ops"]["total"].as_u64().unwrap_or(0);
            assert!(total_ops > 0 || !tier["trap_or_stop"].is_null(), "bot tier {target} must show real metered execution or a recorded graceful stop");
            assert_eq!(tier["ops"]["frames_over_budget"].as_u64().unwrap_or(1), 0, "bot tier {target} exceeded its real frame meter");
            assert_eq!(tier["memory_bytes"]["within_hard_limit"].as_bool().unwrap_or(false), true, "bot tier {target} exceeded the 32 MiB linear-memory limit");
        } else {
            assert_eq!(tier["status"], "NOT_RUN_HOST_SPAWN_CAP");
            assert_eq!(tier["frames_run"].as_u64(), Some(0));
            assert_eq!(tier["spawn_performed"], false);
        }
        if tier["artifact"]["sha256"] != meta["sha256"] || tier["artifact_changed_during_run"].as_bool() != Some(false) { artifact_mismatch = true; }
        tiers.push(tier);
    }
    let skipped_tiers: Vec<serde_json::Value> = tiers.iter().filter(|tier| tier["executed"] == false).map(|tier| serde_json::json!({"requested_own": tier["requested_own"], "status": tier["status"], "host_own_spawn_cap": tier["host_own_spawn_cap"]})).collect();
    let executed_tier_count = tiers.iter().filter(|tier| tier["executed"].as_bool() == Some(true)).count();
    let summary = serde_json::json!({
        "task": "task-11 skylyn_scale_bot_metered_stress",
        "fixture": "real_wasm_retail_headless",
        "real_wasm": executed_tier_count > 0,
        "executed_tiers": executed_tier_count,
        "synthetic": false,
        "tag": scale_tag(),
        "artifact": meta,
        "host_own_spawn_cap": max_host_own(),
        "counts": counts,
        "frames": frames,
        "artifact_mismatch_tiers_present": artifact_mismatch,
        "skipped_tiers": skipped_tiers,
        "tiers": tiers,
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        "synthetic_20k": {"status": "separate_pure_core_tests", "note": "pure core 20k stress lives in skylyn-vera20k src/core/{projection,intent_queue,work_queue}.rs (e.g. scale_17_to_20k_own_and_contacts_with_memory_report, projection_batch_slices_20k_at_100_units_per_frame) and is separate from this real WASM/Host fixture; never labelled real gameplay"},
    });
    let (json_path, log_path) = write_outputs("bot-stress", &summary, &raw);
    println!("SKYLYN_SCALE bot stress: {} tiers -> json {} log {}", counts.len(), json_path.display(), log_path.display());
    for tier in &summary["tiers"].as_array().cloned().unwrap_or_default() {
        if tier["executed"] == false {
            println!("SKYLYN_SCALE bot tier requested={} status={} frames=0 spawn_cap={}", tier["requested_own"], tier["status"], tier["host_own_spawn_cap"]);
        } else {
            println!("SKYLYN_SCALE bot tier requested={} actual={} frames={} ops[p50={} p95={} p99={} max={}] mem_high_water={} trap_or_stop={}",
                tier["objects"]["requested_own"], tier["objects"]["spawn"]["final_total"], tier["frames_run"],
                tier["ops"]["p50"], tier["ops"]["p95"], tier["ops"]["p99"], tier["ops"]["max"],
                tier["memory_bytes"]["high_water"], tier["trap_or_stop"]);
        }
    }
    assert_eq!(artifact_mismatch, false, "one or more Bot tiers were read from a different artifact than recorded (artifact rebuilt mid-run); wait for freeze and rerun");
}

#[test]
#[ignore = "requires RA2_DIR and rebuilt SkyLyn Bot WASM artifact"]
fn skylyn_scale_bot_budget_ladder() {
    if crate::rules::retail_ini_fixture::retail_assets().is_none() {
        if std::env::var_os("VERA20K_REQUIRE_RETAIL_ASSETS").is_some() { panic!("real bot scale fixture requires RA2_DIR"); }
        eprintln!("SKIPPED: real bot budget ladder needs RA2_DIR");
        return;
    }
    let path = wasm_path("VERA20K_SKYLYN_BOT_WASM", "../skylyn-vera20k/adapters/vera20k-bot/target/wasm32-unknown-unknown/release/skylyn_bot.wasm");
    if !path.is_file() { eprintln!("SKIPPED: real bot wasm not found at {}", path.display()); return; }
    let bytes = std::fs::read(&path).expect("real bot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let own = env_counts("SKYLYN_SCALE_LADDER_OWN", &[17])[0];
    let budgets: Vec<u64> = std::env::var("SKYLYN_SCALE_BUDGETS")
        .map(|v| v.split(',').filter_map(|part| part.trim().parse::<u64>().ok()).collect())
        .unwrap_or_else(|_| vec![500_000, 250_000, 100_000]);
    let frames = env_usize("SKYLYN_SCALE_FRAMES", 30);
    let mut raw = Vec::new();
    let mut tiers = Vec::new();
    for &budget in &budgets {
        let tier = run_bot_tier(&meta, own, frames, Some(budget), &mut raw);
        assert!(tier["frames_run"].as_u64().unwrap_or(0) >= 1);
        let effective = tier["budget_override_effective"].as_bool().unwrap_or(false);
        if effective {
            assert_eq!(tier["slot_budget"].as_u64(), Some(budget), "test-only budget override must be the active slot budget");
            assert_eq!(tier["budget_override_status"], "APPLIED");
            assert_eq!(tier["ops"]["frames_over_budget"].as_u64().unwrap_or(1), 0, "budget {budget} exceeded");
        } else {
            // ExtModulesSlotExt only changes frame_budget; run_ext_module_phase_impl
            // resets frame_budget from base_budget+seats*seat_budget each frame. Record
            // the Host API gap explicitly (NOT_SUPPORTED), never as a lowered-budget run.
            assert_eq!(tier["slot_budget"].as_u64(), Some(crate::sim::ext_modules::BOT_FRAME_BUDGET));
            assert_eq!(tier["budget_override_status"], "NOT_SUPPORTED");
            assert_eq!(tier["budget_override_effective"], false);
        }
        assert_eq!(tier["memory_bytes"]["within_hard_limit"].as_bool().unwrap_or(false), true);
        let total_ops = tier["ops"]["total"].as_u64().unwrap_or(0);
        assert!(total_ops > 0 || !tier["trap_or_stop"].is_null(), "budget tier {budget} must execute or record stop");
        tiers.push(tier);
    }
    let all_effective = tiers.iter().all(|tier| tier["budget_override_effective"].as_bool().unwrap_or(false));
    let summary = serde_json::json!({
        "task": "task-11 skylyn_scale_bot_budget_ladder",
        "fixture": "real_wasm_retail_headless",
        "real_wasm": true,
        "synthetic": false,
        "tag": scale_tag(),
        "artifact": meta,
        "own_requested": own,
        "frames": frames,
        "budgets": budgets,
        "tiers": tiers,
        "supported": all_effective,
        "budget_override_status": if all_effective { "APPLIED" } else { "NOT_SUPPORTED" },
        "low_budget_rows_are_not_real_low_budget_runs": !all_effective,
        "note": "ExtModulesSlotExt::set_slot_frame_budget_for_test writes slot.frame_budget, but run_ext_module_phase_impl resets slot.frame_budget = base_budget + seats*seat_budget before modules run each frame; observed_frame_budgets shows the real 500000 budget and every tier is labelled budget_override_effective=false / budget_override_status=NOT_SUPPORTED. These rows must not be read as 250k/100k enforced-budget runs.",
        "host_api_gap": "Bot base_budget override for real low-budget WASM runs is NOT_SUPPORTED by ExtModulesSlotExt; a Host test hook that changes slot.base_budget is required. Copilot low-budget runs use ClientModule::load budget directly and are real.",
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
    });
    let (json_path, log_path) = write_outputs("bot-budget", &summary, &raw);
    println!("SKYLYN_SCALE bot budget ladder: {} tiers -> json {} log {}", budgets.len(), json_path.display(), log_path.display());
    for tier in &summary["tiers"].as_array().cloned().unwrap_or_default() {
        println!("SKYLYN_SCALE bot requested_budget={} override_status={} effective_budget={} actual_own={} frames={} ops[p50={} p95={} p99={} max={}] mem_high_water={} trap_or_stop={}",
            tier["budget_override_for_test"], tier["budget_override_status"], tier["slot_budget"], tier["objects"]["spawn"]["final_total"], tier["frames_run"],
            tier["ops"]["p50"], tier["ops"]["p95"], tier["ops"]["p99"], tier["ops"]["max"],
            tier["memory_bytes"]["high_water"], tier["trap_or_stop"]);
    }
}

#[test]
#[ignore = "requires RA2_DIR and rebuilt SkyLyn Copilot WASM artifact"]
fn skylyn_scale_copilot_metered_stress() {
    if crate::rules::retail_ini_fixture::retail_assets().is_none() {
        if std::env::var_os("VERA20K_REQUIRE_RETAIL_ASSETS").is_some() { panic!("real Copilot scale fixture requires RA2_DIR"); }
        eprintln!("SKIPPED: real Copilot scale fixture needs RA2_DIR");
        return;
    }
    let path = wasm_path("VERA20K_TEST_COPILOT_WASM", "../skylyn-vera20k/adapters/vera20k-copilot/target/wasm32-unknown-unknown/release/skylyn_ra2_copilot.wasm");
    if !path.is_file() { eprintln!("SKIPPED: real Copilot wasm not found at {}", path.display()); return; }
    let bytes = std::fs::read(&path).expect("real Copilot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let counts = env_counts("SKYLYN_SCALE_COUNTS", &[17, 100, 1000, 5000, 10000, 20000]);
    let frames = env_usize("SKYLYN_SCALE_FRAMES", 30);
    let hotkey = std::env::var("SKYLYN_SCALE_COPILOT_HOTKEY").unwrap_or_else(|_| "SkyLynOpening".to_owned());
    let budget = env_u64("SKYLYN_SCALE_COPILOT_BUDGET", CLIENT_FRAME_BUDGET);
    let budget_override = (budget != CLIENT_FRAME_BUDGET).then_some(budget);
    let mut raw = Vec::new();
    let mut tiers = Vec::new();
    let mut artifact_mismatch = false;
    for &target in &counts {
        let frames_for_tier = tier_frames(target, frames);
        let tier = run_copilot_tier(&meta, target, frames_for_tier, budget_override, &hotkey, &mut raw);
        let executed = tier["executed"].as_bool().unwrap_or(true);
        if executed {
            assert!(tier["frames_run"].as_u64().unwrap_or(0) >= 1, "Copilot tier {target} must execute at least one render frame");
            assert!(!tier["hotkeys"].as_array().is_some_and(Vec::is_empty), "Copilot must register its hotkeys on client_on_start");
        } else {
            assert_eq!(tier["status"], "NOT_RUN_HOST_SPAWN_CAP");
            assert_eq!(tier["frames_run"].as_u64(), Some(0));
            assert_eq!(tier["spawn_performed"], false);
        }
        if tier["artifact"]["sha256"] != meta["sha256"] || tier["artifact_changed_during_run"].as_bool() != Some(false) { artifact_mismatch = true; }
        tiers.push(tier);
    }
    let skipped_tiers: Vec<serde_json::Value> = tiers.iter().filter(|tier| tier["executed"] == false).map(|tier| serde_json::json!({"requested_own": tier["requested_own"], "status": tier["status"], "host_own_spawn_cap": tier["host_own_spawn_cap"]})).collect();
    let executed_tier_count = tiers.iter().filter(|tier| tier["executed"].as_bool() == Some(true)).count();
    let summary = serde_json::json!({
        "task": "task-11 skylyn_scale_copilot_metered_stress",
        "fixture": "real_wasm_retail_headless_client",
        "real_wasm": executed_tier_count > 0,
        "executed_tiers": executed_tier_count,
        "synthetic": false,
        "tag": scale_tag(),
        "artifact": meta,
        "host_own_spawn_cap": max_host_own(),
        "counts": counts,
        "frames": frames,
        "hotkey": hotkey,
        "budget": budget,
        "artifact_mismatch_tiers_present": artifact_mismatch,
        "skipped_tiers": skipped_tiers,
        "tiers": tiers,
        "meter_limitations": {
            "guest_ops": "not exposed by public ClientModule API; real CLIENT_FRAME_BUDGET meter is enforced internally",
            "linear_memory": "not exposed by public ClientModule API; Limits::PLAYER=32MiB is enforced internally",
            "host_calls": "counted at ClientHost boundary as a proxy for activity, not guest instruction ops",
        },
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        "synthetic_20k": {"status": "separate_pure_core_tests", "note": "pure core 20k stress lives in skylyn-vera20k src/core/{projection,intent_queue,work_queue}.rs and is separate from this real WASM/Host fixture; never labelled real gameplay"},
    });
    let (json_path, log_path) = write_outputs("copilot-stress", &summary, &raw);
    println!("SKYLYN_SCALE copilot stress: {} tiers -> json {} log {}", counts.len(), json_path.display(), log_path.display());
    for tier in &summary["tiers"].as_array().cloned().unwrap_or_default() {
        if tier["executed"] == false {
            println!("SKYLYN_SCALE copilot tier requested={} status={} frames=0 spawn_cap={}", tier["requested_own"], tier["status"], tier["host_own_spawn_cap"]);
        } else {
            println!("SKYLYN_SCALE copilot tier requested={} actual={} frames={} orders={} messages={} fault={} host_calls={} frame_ms_max={}",
                tier["objects"]["requested_own"], tier["objects"]["spawn"]["final_total"], tier["frames_run"],
                tier["orders"]["sent_count"], tier["messages"]["count"], tier["fault"], tier["host_calls_total"], tier["frame_wall_ms"]["max"]);
        }
    }
    assert_eq!(artifact_mismatch, false, "one or more Copilot tiers were read from a different artifact than recorded (artifact rebuilt mid-run); wait for freeze and rerun");
}

#[test]
#[ignore = "requires RA2_DIR and rebuilt SkyLyn Copilot WASM artifact"]
fn skylyn_scale_copilot_budget_ladder() {
    if crate::rules::retail_ini_fixture::retail_assets().is_none() {
        if std::env::var_os("VERA20K_REQUIRE_RETAIL_ASSETS").is_some() { panic!("real Copilot budget ladder requires RA2_DIR"); }
        eprintln!("SKIPPED: real Copilot budget ladder needs RA2_DIR");
        return;
    }
    let path = wasm_path("VERA20K_TEST_COPILOT_WASM", "../skylyn-vera20k/adapters/vera20k-copilot/target/wasm32-unknown-unknown/release/skylyn_ra2_copilot.wasm");
    if !path.is_file() { eprintln!("SKIPPED: real Copilot wasm not found at {}", path.display()); return; }
    let bytes = std::fs::read(&path).expect("real Copilot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let own = env_counts("SKYLYN_SCALE_LADDER_OWN", &[17])[0];
    let budgets: Vec<u64> = std::env::var("SKYLYN_SCALE_COPILOT_BUDGETS")
        .map(|v| v.split(',').filter_map(|part| part.trim().parse::<u64>().ok()).collect())
        .unwrap_or_else(|_| vec![500_000, 250_000, 100_000]);
    let frames = env_usize("SKYLYN_SCALE_FRAMES", 30);
    let hotkey = std::env::var("SKYLYN_SCALE_COPILOT_HOTKEY").unwrap_or_else(|_| "SkyLynOpening".to_owned());
    let mut raw = Vec::new();
    let mut tiers = Vec::new();
    for &budget in &budgets {
        let override_budget = (budget != CLIENT_FRAME_BUDGET).then_some(budget);
        let tier = run_copilot_tier(&meta, own, frames, override_budget, &hotkey, &mut raw);
        assert!(tier["frames_run"].as_u64().unwrap_or(0) >= 1, "Copilot budget {budget} must execute at least one render frame");
        assert_eq!(tier["slot_budget"].as_u64(), Some(budget), "ClientModule::load must receive the requested budget");
        assert!(!tier["hotkeys"].as_array().is_some_and(Vec::is_empty), "Copilot must register its hotkeys");
        tiers.push(tier);
    }
    let summary = serde_json::json!({
        "task": "task-11 skylyn_scale_copilot_budget_ladder",
        "fixture": "real_wasm_retail_headless_client",
        "real_wasm": true,
        "synthetic": false,
        "tag": scale_tag(),
        "artifact": meta,
        "own_requested": own,
        "frames": frames,
        "budgets": budgets,
        "tiers": tiers,
        "note": "Copilot budgets below CLIENT_FRAME_BUDGET are real ClientModule::load budgets for this fixture; product default 500000 is unchanged",
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
    });
    let (json_path, log_path) = write_outputs("copilot-budget", &summary, &raw);
    println!("SKYLYN_SCALE copilot budget ladder: {} tiers -> json {} log {}", budgets.len(), json_path.display(), log_path.display());
    for tier in &summary["tiers"].as_array().cloned().unwrap_or_default() {
        println!("SKYLYN_SCALE copilot budget={} actual_own={} frames={} orders={} messages={} fault={} host_calls={}",
            tier["slot_budget"], tier["objects"]["spawn"]["final_total"], tier["frames_run"],
            tier["orders"]["sent_count"], tier["messages"]["count"], tier["fault"], tier["host_calls_total"]);
    }
}

#[test]
#[ignore = "requires RA2_DIR and rebuilt SkyLyn Bot WASM artifact"]
fn skylyn_scale_multi_bot_frame_time() {
    if crate::rules::retail_ini_fixture::retail_assets().is_none() {
        if std::env::var_os("VERA20K_REQUIRE_RETAIL_ASSETS").is_some() { panic!("real multi-bot fixture requires RA2_DIR"); }
        eprintln!("SKIPPED: real multi-bot fixture needs RA2_DIR");
        return;
    }
    let path = wasm_path("VERA20K_SKYLYN_BOT_WASM", "../skylyn-vera20k/adapters/vera20k-bot/target/wasm32-unknown-unknown/release/skylyn_bot.wasm");
    if !path.is_file() { eprintln!("SKIPPED: real bot wasm not found at {}", path.display()); return; }
    let bytes = std::fs::read(&path).expect("real bot wasm reads");
    let meta = artifact_meta(&path, &bytes);
    let seats_requested = env_usize("SKYLYN_SCALE_BOT_SEATS", 4);
    let own = env_counts("SKYLYN_SCALE_MULTI_OWN", &[17])[0];
    let frames = env_usize("SKYLYN_SCALE_FRAMES", 30);
    let total_own_requested = seats_requested.saturating_mul(own);
    if total_own_requested > max_host_own() {
        let cap = max_host_own();
        let raw = vec![format!("SKYLYN_SCALE multi-bot total_own_requested={total_own_requested} exceeds SKYLYN_SCALE_MAX_HOST_OWN={cap}; NOT_RUN_HOST_SPAWN_CAP (OOM risk, no objects spawned)")];
        let summary = serde_json::json!({
            "task": "task-11 skylyn_scale_multi_bot_frame_time",
            "fixture": "real_wasm_retail_headless_multi_bot",
            "real_wasm": false,
            "wasm_artifact_real": true,
            "synthetic": false,
            "executed": false,
            "status": "NOT_RUN_HOST_SPAWN_CAP",
            "oom_risk": true,
            "tag": scale_tag(),
            "artifact": meta,
            "seats_requested": seats_requested,
            "own_target_per_bot": own,
            "total_own_requested": total_own_requested,
            "host_own_spawn_cap": cap,
            "frames": frames,
            "spawn_performed": false,
            "reason": "total requested own objects exceed the hard Host spawn cap; no objects spawned to avoid multi-GB OOM risk",
            "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        });
        let (json_path, log_path) = write_outputs("multi-bot", &summary, &raw);
        println!("SKYLYN_SCALE multi-bot requested_total_own={} status=NOT_RUN_HOST_SPAWN_CAP cap={} json={} log={}", total_own_requested, cap, json_path.display(), log_path.display());
        return;
    }
    let mut raw = Vec::new();
    let tier = run_multi_bot_tier(&meta, seats_requested, own, frames, &mut raw);
    assert!(tier["frames_run"].as_u64().unwrap_or(0) >= 1, "multi-bot must run at least one frame");
    assert!(tier["seats_admitted"].as_u64().unwrap_or(0) >= 1, "at least one bot seat admitted");
    assert_eq!(tier["artifact"]["sha256"], meta["sha256"], "multi-bot tier was read from a different artifact than recorded; wait for artifact freeze and rerun");
    assert_eq!(tier["artifact_changed_during_run"], false);
    for seat in tier["per_seat"].as_array().cloned().unwrap_or_default() {
        assert_eq!(seat["memory_bytes"]["within_hard_limit"].as_bool(), Some(true), "multi-bot seat memory must stay in 32 MiB limit");
        let total_ops = seat["ops"]["total"].as_u64().unwrap_or(0);
        assert!(total_ops > 0 || !seat["trap_or_stop"].is_null(), "each multi-bot seat executes real metered frames or records stop");
        assert_eq!(seat["ops"]["frames_over_budget"].as_u64().unwrap_or(1), 0, "multi-bot seat exceeded its frame meter");
    }
    let summary = serde_json::json!({
        "task": "task-11 skylyn_scale_multi_bot_frame_time",
        "fixture": "real_wasm_retail_headless_multi_bot",
        "real_wasm": true,
        "synthetic": false,
        "tag": scale_tag(),
        "artifact": meta,
        "seats_requested": seats_requested,
        "own_target_per_bot": own,
        "frames": frames,
        "multi_bot": tier,
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON},
        "note": "actual multi-seat Host frame wall time with real Bot WASM on up to 7 AI seats; launch supports 8 player slots, not 120",
    });
    let (json_path, log_path) = write_outputs("multi-bot", &summary, &raw);
    println!("SKYLYN_SCALE multi-bot: json {} log {}", json_path.display(), log_path.display());
    for seat in tier["per_seat"].as_array().cloned().unwrap_or_default() {
        println!("SKYLYN_SCALE multi-bot seat={} house={} frames={} ops[p50={} p95={} p99={} max={}] mem_high_water={} trap_or_stop={}",
            seat["seat"], seat["house"], seat["frames_run"], seat["ops"]["p50"], seat["ops"]["p95"], seat["ops"]["p99"], seat["ops"]["max"], seat["memory_bytes"]["high_water"], seat["trap_or_stop"]);
    }
    println!("SKYLYN_SCALE multi-bot frame_ms[p50={} p95={} p99={} max={}]", tier["frame_wall_ms"]["p50"], tier["frame_wall_ms"]["p95"], tier["frame_wall_ms"]["p99"], tier["frame_wall_ms"]["max"]);
}
#[test]
fn skylyn_scale_status_and_120_seat_blocked() {
    assert_eq!(crate::skirmish_launch::SKIRMISH_PLAYER_SLOT_COUNT, 8, "launch slot limit evidence for real 1v119 BLOCKED");
    assert_eq!(crate::sim::ext_modules::BOT_FRAME_BUDGET, 500_000);
    assert_eq!(CLIENT_FRAME_BUDGET, 500_000);
    assert_eq!(Limits::BOT.memory_bytes, 32 << 20);
    let raw = vec![
        format!("SKYLYN_SCALE status real_1v119={REAL_1V119_STATUS} reason={REAL_1V119_REASON}"),
        "SKYLYN_SCALE status synthetic_20k=NOT_RUN_IN_HOST_FIXTURE (pure core 20k tests owned by skylyn core tasks; distinguished from real gameplay)".to_owned(),
        "SKYLYN_SCALE status bot_tiers=17,100,1000,5000,10000,20000 via SKYLYN_SCALE_COUNTS; 10000/20000 default NOT_RUN_HOST_SPAWN_CAP/OOM-risk (hard cap 5000); multi-bot seats=4 default (max 7 AI seats; SKIRMISH_PLAYER_SLOT_COUNT=8)".to_owned(),
        "SKYLYN_SCALE status bot_budget_override=NOT_SUPPORTED (set_slot_frame_budget_for_test overwritten each frame from base_budget+seats*seat_budget)".to_owned(),
    ];
    let status = serde_json::json!({
        "task": "task-11 skylyn_scale_status",
        "tag": scale_tag(),
        "real_1v119": {"status": REAL_1V119_STATUS, "reason": REAL_1V119_REASON, "evidence": {"SKIRMISH_PLAYER_SLOT_COUNT": crate::skirmish_launch::SKIRMISH_PLAYER_SLOT_COUNT, "SKIRMISH_AI_SLOT_COUNT": crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT}},
        "real_wasm_tiers": {
            "bot": "skylyn_scale_bot_metered_stress (ignored; env-gated RA2_DIR + rebuilt skylyn_bot.wasm; tiers default 17,100,1000,5000,10000,20000; records per-frame Host fuel, memory, guest log scalars, traps/stops)",
            "copilot": "skylyn_scale_copilot_metered_stress (ignored; env-gated RA2_DIR + rebuilt skylyn_ra2_copilot.wasm; records per-frame host calls, order submissions, unit entries, queue depth, fault)",
            "multi_bot": "skylyn_scale_multi_bot_frame_time (ignored; 4 default seats, up to 7 AI seats, actual frame wall time + per-seat fuel/memory/status)",
            "budget_ladders": "skylyn_scale_copilot_budget_ladder (real ClientModule::load budgets 500k/250k/100k); skylyn_scale_bot_budget_ladder rows explicitly marked NOT_SUPPORTED for lowered budgets",
        },
        "host_own_spawn_cap": 5000,
        "extreme_tiers": {"10000": "NOT_RUN_HOST_SPAWN_CAP / OOM-risk (hard cap 5000; probe at 10k/20k reached ~14GB and was killed)", "20000": "NOT_RUN_HOST_SPAWN_CAP / OOM-risk", "pure_core_20k_tests": ["skylyn-vera20k src/core/projection.rs::scale_17_to_20k_own_and_contacts_with_memory_report", "skylyn-vera20k src/core/projection.rs::projection_batch_slices_20k_at_100_units_per_frame", "skylyn-vera20k src/core/intent_queue.rs 20k burst tests", "skylyn-vera20k src/core/work_queue.rs 20k bounded tests"]},
        "synthetic_20k": {"status": "separate_pure_core_tests", "note": "real >5000-own Host spawn is NOT_RUN_HOST_SPAWN_CAP/OOM-risk; pure core 20k tests provide separate capacity coverage and are never labelled real gameplay"},
        "limits": {"bot_frame_ops": crate::sim::ext_modules::BOT_FRAME_BUDGET, "client_frame_ops": CLIENT_FRAME_BUDGET, "bot_memory_bytes": Limits::BOT.memory_bytes, "player_memory_bytes": Limits::PLAYER.memory_bytes},
        "meter_limitations": {"client_guest_ops": "not exposed by public ClientModule API", "client_memory_high_water": "not exposed by public ClientModule API", "bot_orders_count": "Bot StandardPlayer order_at queue has no public per-frame count/readback on ExtModules", "bot_low_budget_fixture": "NOT_SUPPORTED: ExtModulesSlotExt has no base_budget setter; Slot.frame_budget is overwritten each frame from base_budget+seats*seat_budget so Bot real low-budget (<500K) runs require a Host test hook (Copilot supports ClientModule::load budget directly for real low-budget runs)", "scheduler_internal_metrics": "units processed/decided/queued/submitted/queue wait/projection update latency are not exposed by current Host public API; Bot harness captures any key=value diagnostics SkyLyn logs into guest_log_scalars_latest and leaves unobserved fields null with reasons; Copilot host boundary records orders/unit entries/queue depth/host calls per frame"},
    });
    let (json_path, log_path) = write_outputs("status", &status, &raw);
    println!("SKYLYN_SCALE status json={} log={} real_1v119={REAL_1V119_STATUS}", json_path.display(), log_path.display());
}
