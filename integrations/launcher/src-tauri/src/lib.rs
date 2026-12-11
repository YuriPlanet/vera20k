mod catalog;
mod config;
mod deep_link;
mod diagnostics;
mod discord_rpc;
mod lobby_v4;
mod map_preview;
mod relay_probes;
mod updater;
mod vera_cli;

use catalog::{
    delete_replay_file, import_map_files, launch_replay_managed, rename_replay_file,
    scan_local_maps, scan_local_mods, scan_local_replays, HdMapPreview, LocalMapCatalog,
    LocalMapEntry, LocalModCatalog, LocalReplayCatalog, MapCardPreview,
};
use config::{DetectedInstall, LauncherConfig, WindowBounds};
use deep_link::{DeepLinkAction, PendingDeepLinks};
use diagnostics::{DiagnosticsExportRequest, DiagnosticsExportResult};
use discord_rpc::{DiscordPresencePayload, DiscordRpcManager, DiscordRpcStatus};
use lobby_v4::{
    get_remembered_account, LobbyEventsPayload, LobbyManager, LobbySnapshotEvent,
    LobbyStatsResponse, OnlineMapCatalogResponse, RememberedInfo, RoomMapDownloadResult,
    RoomMapProbeResult, RoomMapUploadResult, SessionStatusEvent, SignInRequest,
};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent};
use updater::{DownloadState, InstallApplyResult, InstallerDownloadResult, UpdateCheckResult};
use vera_cli::{
    build_campaign_spawn_ini, build_skirmish_spawn_ini, query_version, run_generate_map,
    run_probe_with_lang, spawn_engine_managed, stop_running_process, CampaignLaunchRequest,
    EngineRunningState, GenerateMapRequest, LaunchResponse, RawSpawnLaunchRequest, RunningEngine,
    SkirmishLaunchRequest,
};

#[tauri::command]
fn get_config() -> LauncherConfig {
    config::load_config()
}

#[tauri::command]
fn save_config(cfg: LauncherConfig) -> Result<(), String> {
    config::save_config(&cfg)
}

#[tauri::command]
async fn detect_install(
    current_bin: Option<String>,
    current_ra2_dir: Option<String>,
) -> Result<DetectedInstall, String> {
    tauri::async_runtime::spawn_blocking(move || {
        config::detect_install(current_bin.as_deref(), current_ra2_dir.as_deref())
    })
    .await
    .map_err(|e| format!("detect_install worker failed: {e}"))
}

#[tauri::command]
async fn vera_version(vera_bin: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || query_version(&vera_bin))
        .await
        .map_err(|e| format!("vera_version worker failed: {e}"))?
}

#[tauri::command]
async fn vera_probe(
    vera_bin: String,
    ra2_dir: Option<String>,
    mod_folder: Option<String>,
    map_file: Option<String>,
    lang: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        run_probe_with_lang(
            &vera_bin,
            ra2_dir.as_deref(),
            mod_folder.as_deref(),
            map_file.as_deref(),
            lang.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("vera_probe worker failed: {e}"))?
}

#[tauri::command]
async fn vera_generate_map(req: GenerateMapRequest) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || run_generate_map(&req))
        .await
        .map_err(|e| format!("vera_generate_map worker failed: {e}"))?
}

#[tauri::command]
async fn list_local_maps(
    vera_bin: Option<String>,
    ra2_dir: Option<String>,
    custom_maps_dir: Option<String>,
) -> Result<LocalMapCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scan_local_maps(
            vera_bin.as_deref(),
            ra2_dir.as_deref(),
            custom_maps_dir.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("list_local_maps worker failed: {e}"))
}

#[tauri::command]
async fn list_local_mods(vera_bin: Option<String>) -> Result<LocalModCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || scan_local_mods(vera_bin.as_deref()))
        .await
        .map_err(|e| format!("list_local_mods worker failed: {e}"))
}

#[tauri::command]
async fn list_local_replays(vera_bin: Option<String>) -> Result<LocalReplayCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || scan_local_replays(vera_bin.as_deref()))
        .await
        .map_err(|e| format!("list_local_replays worker failed: {e}"))
}

#[tauri::command]
async fn render_map_preview(
    vera_bin: String,
    ra2_dir: String,
    map_path: String,
    max_width: Option<u32>,
    max_height: Option<u32>,
    thumbnail_only: Option<bool>,
) -> Result<HdMapPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::render_map_preview_blocking(
            &vera_bin,
            &ra2_dir,
            &map_path,
            max_width.unwrap_or(1600),
            max_height.unwrap_or(1200),
            thumbnail_only.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("Map preview worker failed: {e}"))?
}

#[tauri::command]
async fn inspect_map_card_previews(
    vera_bin: Option<String>,
    map_paths: Vec<String>,
) -> Result<Vec<MapCardPreview>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::inspect_map_card_previews_blocking(vera_bin.as_deref(), &map_paths)
    })
    .await
    .map_err(|e| format!("inspect_map_card_previews worker failed: {e}"))
}

#[tauri::command]
async fn get_cached_map_preview_paths(
    vera_bin: Option<String>,
    map_paths: Vec<String>,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        catalog::get_cached_map_preview_paths_blocking(vera_bin.as_deref(), &map_paths)
    })
    .await
    .map_err(|e| format!("get_cached_map_preview_paths worker failed: {e}"))
}

#[tauri::command]
fn launch_skirmish(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    req: SkirmishLaunchRequest,
) -> Result<LaunchResponse, String> {
    if req.map_path.trim().is_empty() {
        return Err("Select or generate a map file before launching Skirmish.".to_string());
    }
    let ini = build_skirmish_spawn_ini(&req)?;
    let label = if req.scenario.trim().is_empty() {
        "Skirmish".to_string()
    } else {
        format!("Skirmish: {}", req.scenario.trim())
    };
    spawn_engine_managed(
        &app,
        &running,
        &req.vera_bin,
        &req.ra2_dir,
        req.mod_folder.as_deref(),
        Some(&ini),
        Some(&req.map_path),
        "skirmish",
        &label,
    )
}

#[tauri::command]
fn launch_campaign(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    req: CampaignLaunchRequest,
) -> Result<LaunchResponse, String> {
    let ini = build_campaign_spawn_ini(&req);
    let label = format!("Campaign: {}", req.scenario.trim());
    spawn_engine_managed(
        &app,
        &running,
        &req.vera_bin,
        &req.ra2_dir,
        req.mod_folder.as_deref(),
        Some(&ini),
        None,
        "campaign",
        &label,
    )
}

#[tauri::command]
fn launch_raw_spawn(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    req: RawSpawnLaunchRequest,
) -> Result<LaunchResponse, String> {
    spawn_engine_managed(
        &app,
        &running,
        &req.vera_bin,
        &req.ra2_dir,
        req.mod_folder.as_deref(),
        Some(&req.spawn_ini),
        req.map_path.as_deref(),
        "spawn",
        &req.label,
    )
}

#[tauri::command]
fn launch_vera_game(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
) -> Result<LaunchResponse, String> {
    spawn_engine_managed(
        &app,
        &running,
        &vera_bin,
        &ra2_dir,
        mod_folder.as_deref(),
        None,
        None,
        "direct",
        "VERA20k Menu",
    )
}

#[tauri::command]
fn launch_replay(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    replay_path: String,
) -> Result<LaunchResponse, String> {
    launch_replay_managed(&app, &running, &vera_bin, &ra2_dir, &replay_path)
}

#[tauri::command]
fn get_engine_status(running: State<'_, RunningEngine>) -> Option<EngineRunningState> {
    running.current()
}

#[tauri::command]
fn stop_running_engine(running: State<'_, RunningEngine>) -> Result<bool, String> {
    stop_running_process(&running)
}

#[tauri::command]
async fn lobby_stats(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<LobbyStatsResponse, String> {
    lobby.fetch_health_and_stats(lobby_url.as_deref()).await
}

#[tauri::command]
async fn lobby_status(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<SessionStatusEvent, String> {
    Ok(lobby.status(lobby_url.as_deref()).await)
}

#[tauri::command]
fn lobby_remembered(lobby_url: Option<String>) -> Option<RememberedInfo> {
    get_remembered_account(lobby_url.as_deref())
}

#[tauri::command]
async fn lobby_forget_remembered(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<(), String> {
    lobby.forget_remembered(lobby_url.as_deref()).await
}

#[tauri::command]
async fn lobby_sign_in(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    req: SignInRequest,
) -> Result<SessionStatusEvent, String> {
    lobby.sign_in(&app, req).await
}

#[tauri::command]
async fn lobby_sign_out(app: AppHandle, lobby: State<'_, LobbyManager>) -> Result<(), String> {
    lobby.sign_out(&app).await;
    Ok(())
}

#[tauri::command]
async fn lobby_register(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    name: String,
    email: String,
    password: String,
) -> Result<Value, String> {
    lobby
        .account_post(
            Some(&app),
            lobby_url.as_deref(),
            "/v1/accounts/register",
            json!({ "name": name, "email": email, "password": password }),
        )
        .await
}

#[tauri::command]
async fn lobby_verify_account(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    name: String,
    code: String,
) -> Result<Value, String> {
    lobby
        .account_post(
            Some(&app),
            lobby_url.as_deref(),
            "/v1/accounts/verify",
            json!({ "name": name, "code": code }),
        )
        .await
}

#[tauri::command]
async fn lobby_forgot_password(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    identifier: Option<String>,
    name: Option<String>,
) -> Result<Value, String> {
    let target = identifier
        .filter(|s| !s.trim().is_empty())
        .or(name)
        .unwrap_or_default();
    lobby
        .forgot_password(&app, lobby_url.as_deref(), &target)
        .await
}

#[tauri::command]
async fn lobby_reset_password(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    identifier: Option<String>,
    name: Option<String>,
    code: String,
    password: String,
) -> Result<Value, String> {
    let target = identifier
        .filter(|s| !s.trim().is_empty())
        .or(name)
        .unwrap_or_default();
    lobby
        .reset_password(&app, lobby_url.as_deref(), &target, &code, &password)
        .await
}

#[tauri::command]
async fn lobby_request_delete_code(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    identifier: String,
) -> Result<Value, String> {
    lobby
        .request_delete_code(&app, lobby_url.as_deref(), &identifier)
        .await
}

#[tauri::command]
async fn lobby_delete_account(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    identifier: String,
    password: Option<String>,
    code: Option<String>,
) -> Result<Value, String> {
    lobby
        .delete_account(
            &app,
            lobby_url.as_deref(),
            &identifier,
            password.as_deref(),
            code.as_deref(),
        )
        .await
}

#[tauri::command]
async fn lobby_rename_account(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    name: String,
    password: String,
    new_name: String,
) -> Result<Value, String> {
    lobby
        .rename_account(&app, lobby_url.as_deref(), &name, &password, &new_name)
        .await
}

#[tauri::command]
async fn lobby_send_chat(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    text: String,
    to: Option<Vec<String>>,
    action: Option<bool>,
    visit: Option<bool>,
) -> Result<LobbyEventsPayload, String> {
    let mut payload = json!({
        "text": text,
        "to": to.unwrap_or_default(),
        "action": action.unwrap_or(false),
    });
    if visit == Some(true) {
        payload["visit"] = json!(true);
    }
    lobby.send_command(&app, "chat", payload).await
}

#[tauri::command]
async fn lobby_command(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    operation: String,
    payload: Value,
) -> Result<LobbyEventsPayload, String> {
    lobby.send_command(&app, &operation, payload).await
}

#[tauri::command]
async fn lobby_translate(
    lobby: State<'_, LobbyManager>,
    text: String,
    target: String,
) -> Result<Value, String> {
    lobby.translate_text(&text, &target).await
}

#[tauri::command]
async fn lobby_refresh_snapshot(
    lobby: State<'_, LobbyManager>,
) -> Result<LobbySnapshotEvent, String> {
    lobby.fetch_snapshot_internal().await
}

#[tauri::command]
async fn lobby_leaderboard(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    season: Option<u32>,
) -> Result<Value, String> {
    lobby.fetch_leaderboard(lobby_url.as_deref(), season).await
}

#[tauri::command]
async fn lobby_player_profile(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    name: String,
) -> Result<Value, String> {
    lobby.fetch_player_profile(lobby_url.as_deref(), &name).await
}

#[tauri::command]
async fn lobby_map_catalog(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    vera_bin: Option<String>,
) -> Result<OnlineMapCatalogResponse, String> {
    lobby
        .fetch_map_catalog(lobby_url.as_deref(), vera_bin.as_deref())
        .await
}

#[tauri::command]
async fn lobby_download_map(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    vera_bin: Option<String>,
    sha256: String,
    file_name: String,
) -> Result<String, String> {
    lobby
        .download_library_map(
            lobby_url.as_deref(),
            vera_bin.as_deref(),
            &sha256,
            &file_name,
        )
        .await
}

#[tauri::command]
async fn lobby_watch_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    match_id: String,
) -> Result<LaunchResponse, String> {
    lobby
        .watch_match(
            &app,
            &running,
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            &match_id,
        )
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn lobby_create_room(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    name: String,
    max_users: u32,
    password: Option<String>,
    ranked: Option<bool>,
    tournament: Option<u32>,
    quick_match: Option<bool>,
) -> Result<LobbyEventsPayload, String> {
    lobby
        .create_room(
            &app,
            &name,
            max_users,
            password.as_deref().unwrap_or(""),
            ranked.unwrap_or(true),
            tournament.unwrap_or(0),
            quick_match.unwrap_or(false),
        )
        .await
}

#[tauri::command]
async fn lobby_join_room(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    channel: String,
    key: Option<String>,
) -> Result<LobbyEventsPayload, String> {
    lobby
        .join_room(&app, &channel, key.as_deref().unwrap_or(""))
        .await
}

#[tauri::command]
async fn lobby_leave_room(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
) -> Result<LobbyEventsPayload, String> {
    lobby.leave_room(&app).await
}

#[tauri::command]
async fn lobby_start_quick_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    country_idx: i32,
    color_idx: i32,
) -> Result<LobbyEventsPayload, String> {
    lobby
        .start_quick_match(&app, country_idx, color_idx)
        .await
}

#[tauri::command]
async fn lobby_cancel_quick_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
) -> Result<LobbyEventsPayload, String> {
    lobby.cancel_quick_match(&app).await
}

#[tauri::command]
async fn lobby_join_paired_qm(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    target_room: String,
) -> Result<LobbyEventsPayload, String> {
    lobby.join_paired_quick_match(&app, &target_room).await
}

#[tauri::command]
async fn lobby_probe_room_map(
    lobby: State<'_, LobbyManager>,
    vera_bin: String,
    ra2_dir: Option<String>,
    mod_folder: Option<String>,
    map_path: String,
    game_mode_id: Option<i64>,
    room: Option<Value>,
) -> Result<RoomMapProbeResult, String> {
    lobby
        .probe_room_map(
            &vera_bin,
            ra2_dir.as_deref(),
            mod_folder.as_deref(),
            &map_path,
            game_mode_id,
            room.as_ref(),
        )
        .await
}

#[tauri::command]
async fn lobby_upload_room_map(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    map_path: String,
) -> Result<RoomMapUploadResult, String> {
    lobby.upload_room_map(&app, &map_path).await
}

#[tauri::command]
async fn lobby_download_room_map(
    lobby: State<'_, LobbyManager>,
    vera_bin: Option<String>,
    sha256: String,
    file_name: String,
) -> Result<RoomMapDownloadResult, String> {
    lobby
        .download_room_map(vera_bin.as_deref(), &sha256, &file_name)
        .await
}

#[tauri::command]
async fn lobby_resume_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    match_id: String,
) -> Result<Value, String> {
    lobby.resume_match(&app, &match_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn lobby_launch_online_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    game_started: Value,
    host_options: Value,
    map_path: Option<String>,
    back_to_room: Option<bool>,
    tournament: Option<i32>,
) -> Result<LaunchResponse, String> {
    lobby
        .launch_online_match(
            &app,
            &running,
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            &game_started,
            &host_options,
            map_path.as_deref(),
            back_to_room,
            tournament,
        )
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn lobby_resume_online_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    match_id: String,
    game_started: Value,
    host_options: Value,
    pings: Vec<u32>,
    map_path: Option<String>,
    back_to_room: Option<bool>,
    tournament: Option<i32>,
) -> Result<LaunchResponse, String> {
    lobby
        .resume_online_match(
            &app,
            &running,
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            &match_id,
            &game_started,
            &host_options,
            &pings,
            map_path.as_deref(),
            back_to_room,
            tournament,
        )
        .await
}

fn resolve_via_existing_ancestor(path: &Path) -> Option<PathBuf> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path.to_path_buf();
    while !cur.exists() {
        let name = cur.file_name()?.to_os_string();
        tail.push(name);
        cur = cur.parent()?.to_path_buf();
    }
    let mut resolved = std::fs::canonicalize(&cur).ok()?;
    for seg in tail.into_iter().rev() {
        resolved.push(seg);
    }
    Some(resolved)
}

fn is_within_managed_dir(target: &Path, vera_bin: Option<&str>) -> bool {
    let Some(resolved_target) = resolve_via_existing_ancestor(target) else {
        return false;
    };
    let allowed_roots = [config::vera_data_dir(vera_bin), config::app_data_dir()];
    allowed_roots.iter().any(|root| {
        resolve_via_existing_ancestor(root)
            .is_some_and(|resolved_root| resolved_target.starts_with(&resolved_root))
    })
}

#[cfg(windows)]
fn normalize_windows_explorer_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.replace('/', "\\")
}

fn clamp_window_bounds_to_monitors(
    bounds: &WindowBounds,
    monitors: &[(i32, i32, u32, u32)],
) -> Option<(u32, u32, i32, i32)> {
    if bounds.width < 1024 || bounds.height < 680 {
        return None;
    }
    let center_x = bounds.x.saturating_add((bounds.width / 2) as i32);
    let center_y = bounds.y.saturating_add((bounds.height / 2) as i32);
    let &(mon_x, mon_y, mon_w, mon_h) = monitors.iter().find(|&&(pos_x, pos_y, sz_w, sz_h)| {
        bounds.y >= pos_y
            && center_x >= pos_x
            && center_x < pos_x.saturating_add(sz_w as i32)
            && center_y >= pos_y
            && center_y < pos_y.saturating_add(sz_h as i32)
    })?;
    let clamped_w = bounds.width.min(mon_w).max(1024u32.min(mon_w));
    let clamped_h = bounds.height.min(mon_h).max(680u32.min(mon_h));
    let max_x = mon_x.saturating_add(mon_w.saturating_sub(clamped_w) as i32);
    let max_y = mon_y.saturating_add(mon_h.saturating_sub(clamped_h) as i32);
    let clamped_x = bounds.x.clamp(mon_x, max_x.max(mon_x));
    let clamped_y = bounds.y.clamp(mon_y, max_y.max(mon_y));
    Some((clamped_w, clamped_h, clamped_x, clamped_y))
}

#[tauri::command]
fn open_in_file_manager(path: String, create_dir: Option<bool>) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Cannot open an empty path.".to_string());
    }
    let target = PathBuf::from(trimmed);
    if !target.exists() {
        if create_dir == Some(true) {
            let cfg = config::load_config();
            if !is_within_managed_dir(&target, cfg.vera_bin.as_deref()) {
                return Err(format!(
                    "Refusing to create directory outside VERA20k data folders: {trimmed}"
                ));
            }
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("Failed to create directory {trimmed}: {e}"))?;
        } else {
            return Err(format!("Path does not exist: {trimmed}"));
        }
    }

    let canon = std::fs::canonicalize(&target)
        .map_err(|e| format!("Failed to resolve path {trimmed}: {e}"))?;

    #[cfg(target_os = "macos")]
    {
        let is_app_bundle = canon
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        let mut cmd = Command::new("open");
        if canon.is_file() || is_app_bundle {
            cmd.arg("-R").arg("--").arg(&canon);
        } else {
            cmd.arg("--").arg(&canon);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to open Finder: {e}"))?;
        Ok(())
    }

    #[cfg(windows)]
    {
        let normalized = normalize_windows_explorer_path(&canon);
        let mut cmd = Command::new("explorer");
        if canon.is_file() {
            cmd.arg(format!("/select,{normalized}"));
        } else {
            cmd.arg(&normalized);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to open Explorer: {e}"))?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if canon.is_file() {
            canon.parent().unwrap_or(canon.as_path())
        } else {
            canon.as_path()
        };
        Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("Failed to open file manager: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
async fn export_diagnostics_zip(
    req: DiagnosticsExportRequest,
) -> Result<DiagnosticsExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || diagnostics::export_diagnostics_zip(&req))
        .await
        .map_err(|e| format!("export_diagnostics_zip worker failed: {e}"))?
}

#[tauri::command]
async fn import_maps(
    vera_bin: Option<String>,
    src_paths: Vec<String>,
) -> Result<Vec<LocalMapEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || import_map_files(vera_bin.as_deref(), &src_paths))
        .await
        .map_err(|e| format!("import_maps worker failed: {e}"))?
}

#[tauri::command]
fn rename_replay(
    vera_bin: Option<String>,
    replay_path: String,
    new_name: String,
) -> Result<String, String> {
    rename_replay_file(vera_bin.as_deref(), &replay_path, &new_name)
}

#[tauri::command]
fn delete_replay(vera_bin: Option<String>, replay_path: String) -> Result<(), String> {
    delete_replay_file(vera_bin.as_deref(), &replay_path)
}

#[tauri::command]
async fn check_updates(
    current_engine_version: Option<String>,
) -> Result<UpdateCheckResult, String> {
    updater::check_all_updates(current_engine_version).await
}

#[tauri::command]
async fn download_engine_installer(
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    updater::download_verified_engine_installer(&app, dl_state.inner()).await
}

#[tauri::command]
async fn download_launcher_installer(
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    updater::download_verified_launcher_installer(&app, dl_state.inner()).await
}

#[tauri::command]
fn cancel_engine_download(dl_state: State<'_, DownloadState>) -> Result<(), String> {
    dl_state.request_cancel();
    Ok(())
}

#[tauri::command]
async fn install_engine_installer(
    path: String,
    vera_bin: Option<String>,
    ra2_dir: Option<String>,
) -> Result<InstallApplyResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        updater::install_downloaded_engine(&path, vera_bin.as_deref(), ra2_dir.as_deref())
    })
    .await
    .map_err(|e| format!("install_engine_installer worker failed: {e}"))?
}

#[tauri::command]
async fn install_launcher_installer(
    app: AppHandle,
    path: String,
) -> Result<InstallApplyResult, String> {
    tauri::async_runtime::spawn_blocking(move || updater::install_downloaded_launcher(&app, &path))
        .await
        .map_err(|e| format!("install_launcher_installer worker failed: {e}"))?
}

#[tauri::command]
fn open_downloaded_installer(path: String) -> Result<(), String> {
    updater::open_downloaded_installer(&path)
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    updater::open_external_url(&url)
}

#[tauri::command]
async fn configure_discord_rpc(
    enabled: bool,
    app_id: Option<String>,
    rpc: State<'_, DiscordRpcManager>,
) -> Result<DiscordRpcStatus, String> {
    Ok(rpc.configure_async(enabled, app_id).await)
}

#[tauri::command]
fn set_discord_presence(
    payload: Option<DiscordPresencePayload>,
    rpc: State<'_, DiscordRpcManager>,
) -> DiscordRpcStatus {
    rpc.set_presence(payload)
}

#[tauri::command]
fn get_discord_rpc_status(rpc: State<'_, DiscordRpcManager>) -> DiscordRpcStatus {
    rpc.status()
}

#[tauri::command]
fn take_pending_deep_links(pending: State<'_, PendingDeepLinks>) -> Vec<DeepLinkAction> {
    pending.take_all_and_mark_ready()
}

#[tauri::command]
fn request_window_attention(app: AppHandle, critical: Option<bool>) -> Result<bool, String> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(false);
    };
    let focused = win.is_focused().unwrap_or(false);
    let minimized = win.is_minimized().unwrap_or(false);
    if focused && !minimized {
        return Ok(false);
    }
    let kind = if critical == Some(true) {
        tauri::UserAttentionType::Critical
    } else {
        tauri::UserAttentionType::Informational
    };
    win.request_user_attention(Some(kind))
        .map_err(|e| format!("Failed to request window attention: {e}"))?;
    Ok(true)
}

/// The main window starts hidden (tauri.conf.json), so the page can draw its first full frame
/// before anyone sees it. The page shows it with `reveal_main_window`. On a slow start (a first
/// launch, a busy machine) startup shows it after `MAIN_WINDOW_REVEAL_FALLBACK` anyway: the page
/// is still under its cover then, which has the window's own background colour, and fades in when
/// it is ready.
#[derive(Default)]
struct MainWindowReveal(AtomicBool);

const MAIN_WINDOW_REVEAL_FALLBACK: Duration = Duration::from_secs(3);

impl MainWindowReveal {
    /// True for the first caller only, so the startup reveal never shows a window that something
    /// later hid on purpose, such as hiding the launcher while a match runs.
    fn claim(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }
}

fn reveal_main_window_once(app: &AppHandle) {
    if app.state::<MainWindowReveal>().claim() {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.show();
        }
    }
}

#[tauri::command]
fn reveal_main_window(app: AppHandle) {
    reveal_main_window_once(&app);
}

fn dispatch_deep_link(app: &AppHandle, action: DeepLinkAction) {
    if app
        .state::<PendingDeepLinks>()
        .enqueue_or_should_emit(action.clone())
    {
        let _ = app.emit("vera-deep-link", action);
    }
    vera_cli::restore_main_window(app);
}

/// Apply the bundled 20K launcher icon to the macOS Dock and Cmd+Tab switcher
/// at startup so unbundled `tauri dev` runs also display the launcher logo.
#[cfg(target_os = "macos")]
fn set_macos_dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const DOCK_ICON_PNG: &[u8] = include_bytes!("../icons/icon.png");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(DOCK_ICON_PNG);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: called on the main thread during Tauri setup with a valid NSImage.
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

fn cli_version_output<I, S>(args: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter()
        .any(|arg| matches!(arg.as_ref(), "--version" | "-V"))
        .then(|| format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Some(banner) = cli_version_output(std::env::args().skip(1)) {
        println!("{banner}");
        return;
    }
    let initial_cfg = config::load_config();
    vera_cli::recover_orphaned_bundle_config(initial_cfg.vera_bin.as_deref());
    let initial_bounds = initial_cfg.window_bounds.clone();

    tauri::Builder::default()
        .manage(RunningEngine::default())
        .manage(LobbyManager::default())
        .manage(DownloadState::default())
        .manage(DiscordRpcManager::new(
            initial_cfg.discord_rpc_enabled,
            initial_cfg.discord_app_id.clone(),
        ))
        .manage(PendingDeepLinks::default())
        .manage(MainWindowReveal::default())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let links = deep_link::extract_deep_links_from_args(argv.into_iter().skip(1));
            if links.is_empty() {
                vera_cli::restore_main_window(app);
            } else {
                for action in links {
                    dispatch_deep_link(app, action);
                }
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            set_macos_dock_icon();
            for action in deep_link::extract_deep_links_from_args(std::env::args().skip(1)) {
                app.state::<PendingDeepLinks>().push_cold_start(action);
            }
            if let (Some(win), Some(bounds)) = (app.get_webview_window("main"), &initial_bounds) {
                if let Ok(monitors) = win.available_monitors() {
                    let rects: Vec<(i32, i32, u32, u32)> = monitors
                        .iter()
                        .map(|m| {
                            let pos = m.position();
                            let sz = m.size();
                            (pos.x, pos.y, sz.width, sz.height)
                        })
                        .collect();
                    if let Some((w, h, x, y)) = clamp_window_bounds_to_monitors(bounds, &rects) {
                        let _ = win.set_size(PhysicalSize::new(w, h));
                        let _ = win.set_position(PhysicalPosition::new(x, y));
                        if bounds.maximized {
                            let _ = win.maximize();
                        }
                    }
                }
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(MAIN_WINDOW_REVEAL_FALLBACK);
                reveal_main_window_once(&handle);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(true) = event {
                if window.label() == "main" {
                    let _ = window.request_user_attention(None);
                }
            }
            if let WindowEvent::CloseRequested { .. } = event {
                if window.label() == "main" {
                    let is_min = window.is_minimized().unwrap_or(false);
                    if !is_min {
                        if let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) {
                            if size.width >= 400 && size.height >= 300 {
                                let maximized = window.is_maximized().unwrap_or(false);
                                let mut cfg = config::load_config();
                                cfg.window_bounds = Some(WindowBounds {
                                    width: size.width,
                                    height: size.height,
                                    x: pos.x,
                                    y: pos.y,
                                    maximized,
                                });
                                let _ = config::save_config(&cfg);
                            }
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            detect_install,
            vera_version,
            vera_probe,
            vera_generate_map,
            list_local_maps,
            list_local_mods,
            list_local_replays,
            render_map_preview,
            inspect_map_card_previews,
            get_cached_map_preview_paths,
            launch_skirmish,
            launch_campaign,
            launch_raw_spawn,
            launch_vera_game,
            launch_replay,
            get_engine_status,
            stop_running_engine,
            open_in_file_manager,
            export_diagnostics_zip,
            import_maps,
            rename_replay,
            delete_replay,
            check_updates,
            download_engine_installer,
            download_launcher_installer,
            cancel_engine_download,
            install_engine_installer,
            install_launcher_installer,
            open_downloaded_installer,
            open_external_url,
            configure_discord_rpc,
            set_discord_presence,
            get_discord_rpc_status,
            take_pending_deep_links,
            request_window_attention,
            reveal_main_window,
            lobby_stats,
            lobby_status,
            lobby_remembered,
            lobby_forget_remembered,
            lobby_sign_in,
            lobby_sign_out,
            lobby_register,
            lobby_verify_account,
            lobby_forgot_password,
            lobby_reset_password,
            lobby_request_delete_code,
            lobby_delete_account,
            lobby_rename_account,
            lobby_send_chat,
            lobby_command,
            lobby_translate,
            lobby_refresh_snapshot,
            lobby_leaderboard,
            lobby_player_profile,
            lobby_map_catalog,
            lobby_download_map,
            lobby_watch_match,
            lobby_create_room,
            lobby_join_room,
            lobby_leave_room,
            lobby_start_quick_match,
            lobby_cancel_quick_match,
            lobby_join_paired_qm,
            lobby_probe_room_map,
            lobby_upload_room_map,
            lobby_download_room_map,
            lobby_resume_match,
            lobby_launch_online_match,
            lobby_resume_online_match,
        ])
        .build(tauri::generate_context!())
        .expect("error while building VERA 20000 LAUNCHER")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                vera_cli::restore_main_window(app_handle);
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let tauri::RunEvent::Opened { urls } = &event {
                for url in urls {
                    if let Some(action) = deep_link::parse_deep_link(url.as_str()) {
                        dispatch_deep_link(app_handle, action);
                    }
                }
            }
            if let tauri::RunEvent::Exit = event {
                app_handle.state::<DiscordRpcManager>().shutdown();
                let mgr = app_handle.state::<LobbyManager>().inner().clone();
                let app = app_handle.clone();
                tauri::async_runtime::block_on(async move {
                    mgr.sign_out(&app).await;
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_version_flag_prints_package_name_and_version() {
        assert_eq!(
            cli_version_output(["--version"]),
            Some(format!(
                "vera20k-desktop-launcher {}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        assert_eq!(
            cli_version_output(["-V"]),
            Some(format!(
                "vera20k-desktop-launcher {}",
                env!("CARGO_PKG_VERSION")
            ))
        );
        assert_eq!(cli_version_output(["vera20k://join/room1"]), None);
    }

    #[test]
    fn main_window_reveal_is_claimed_only_once() {
        // The page's reveal and the startup fallback both try to show the window; only the first
        // shows it, so a window hidden later on purpose stays hidden.
        let reveal = MainWindowReveal::default();
        assert!(reveal.claim());
        assert!(!reveal.claim());
        assert!(!reveal.claim());
    }

    #[test]
    fn clamp_window_bounds_enforces_titlebar_and_monitor_size() {
        let monitors = vec![(0, 0, 1920, 1080)];

        // Off-screen negative top (hidden titlebar) is rejected
        let off_top = WindowBounds {
            width: 1400,
            height: 900,
            x: 100,
            y: -40,
            maximized: false,
        };
        assert_eq!(clamp_window_bounds_to_monitors(&off_top, &monitors), None);

        // Oversized 4K bounds on a 1080p screen clamp down to 1920x1080
        let oversized = WindowBounds {
            width: 3000,
            height: 2000,
            x: 50,
            y: 50,
            maximized: false,
        };
        assert_eq!(
            clamp_window_bounds_to_monitors(&oversized, &monitors),
            Some((1920, 1080, 0, 0))
        );

        // Normal in-bounds window is preserved
        let normal = WindowBounds {
            width: 1280,
            height: 800,
            x: 120,
            y: 90,
            maximized: false,
        };
        assert_eq!(
            clamp_window_bounds_to_monitors(&normal, &monitors),
            Some((1280, 800, 120, 90))
        );
    }

    #[test]
    fn resolve_via_existing_ancestor_rejects_parent_dir_traversal() {
        assert_eq!(
            resolve_via_existing_ancestor(Path::new("/tmp/foo/../bar")),
            None
        );
    }

    #[test]
    fn tauri_config_enforces_csp_and_bundles_legal_notices() {
        use std::collections::HashMap;
        use tauri::utils::config::{BundleResources, Csp, CspDirectiveSources};

        fn parse_csp_map(csp: &Csp) -> HashMap<String, Vec<String>> {
            let raw_map: HashMap<String, CspDirectiveSources> = csp.clone().into();
            assert!(!raw_map.is_empty(), "CSP directive map must not be empty");
            let mut parsed = HashMap::new();
            for (directive, sources) in raw_map {
                assert!(
                    !directive.trim().is_empty(),
                    "CSP must not contain an empty directive"
                );
                let list: Vec<String> = match sources {
                    CspDirectiveSources::Inline(s) => s.split(' ').map(str::to_string).collect(),
                    CspDirectiveSources::List(v) => v,
                };
                assert!(
                    list.iter().all(|tok| !tok.is_empty()),
                    "CSP directive {directive} contains empty tokens (double spaces?): {list:?}"
                );
                parsed.insert(directive, list);
            }
            parsed
        }

        let cfg: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json must deserialize as tauri::Config");

        let prod_csp = parse_csp_map(
            cfg.app
                .security
                .csp
                .as_ref()
                .expect("production CSP must be configured"),
        );
        let default_src = prod_csp.get("default-src").expect("default-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost"] {
            assert!(default_src.iter().any(|s| s == required), "default-src missing {required}: {default_src:?}");
        }
        let script_src = prod_csp.get("script-src").expect("script-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost"] {
            assert!(script_src.iter().any(|s| s == required), "script-src missing {required}: {script_src:?}");
        }
        assert!(
            !script_src.iter().any(|s| s == "'unsafe-inline'" || s == "'unsafe-eval'"),
            "production script-src must forbid unsafe-inline/unsafe-eval: {script_src:?}"
        );
        let connect_src = prod_csp.get("connect-src").expect("connect-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost", "ipc:", "http://ipc.localhost"] {
            assert!(connect_src.iter().any(|s| s == required), "connect-src missing {required}: {connect_src:?}");
        }
        let media_src = prod_csp.get("media-src").expect("media-src missing");
        for required in ["'self'", "tauri:", "http://tauri.localhost", "blob:"] {
            assert!(media_src.iter().any(|s| s == required), "media-src missing {required}: {media_src:?}");
        }
        let img_src = prod_csp.get("img-src").expect("img-src missing");
        for required in [
            "'self'",
            "tauri:",
            "http://tauri.localhost",
            "data:",
            "blob:",
            "https:",
            "http://127.0.0.1:*",
            "http://localhost:*",
            "http://[::1]:*",
        ] {
            assert!(img_src.iter().any(|s| s == required), "img-src missing {required}: {img_src:?}");
        }
        assert_eq!(prod_csp.get("object-src").map(Vec::as_slice), Some(&["'none'".to_string()][..]));
        assert_eq!(prod_csp.get("frame-src").map(Vec::as_slice), Some(&["'none'".to_string()][..]));
        assert_eq!(prod_csp.get("base-uri").map(Vec::as_slice), Some(&["'self'".to_string()][..]));
        assert_eq!(prod_csp.get("form-action").map(Vec::as_slice), Some(&["'self'".to_string()][..]));

        let dev_csp = parse_csp_map(
            cfg.app
                .security
                .dev_csp
                .as_ref()
                .expect("devCsp must be configured"),
        );
        let dev_connect = dev_csp.get("connect-src").expect("dev connect-src missing");
        for required in [
            "ipc:",
            "http://ipc.localhost",
            "ws://localhost:1420",
            "ws://localhost:1421",
            "http://localhost:1420",
        ] {
            assert!(dev_connect.iter().any(|s| s == required), "dev connect-src missing {required}: {dev_connect:?}");
        }

        assert_eq!(cfg.bundle.license.as_deref(), Some("GPL-3.0-only"));
        let resources = cfg
            .bundle
            .resources
            .as_ref()
            .expect("bundle.resources must include legal/third-party notices");
        let map = match resources {
            BundleResources::Map(m) => m,
            other => panic!("expected map-form bundle.resources, got {other:?}"),
        };
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        for required_dest in ["THIRD_PARTY_NOTICES.md", "LEGAL.md", "LICENSE-GPL"] {
            assert!(
                map.values().any(|dest| dest == required_dest),
                "missing bundled resource destination {required_dest}"
            );
        }
        for (src_rel, dest_rel) in map {
            let abs = manifest_dir.join(src_rel);
            assert!(
                abs.is_file(),
                "bundled resource {src_rel} -> {dest_rel} missing on disk: {}",
                abs.display()
            );
            assert!(
                std::fs::metadata(&abs).unwrap().len() > 100,
                "bundled resource {src_rel} unexpectedly empty: {}",
                abs.display()
            );
        }

        assert!(!cfg.bundle.icon.is_empty(), "bundle.icon must not be empty");
        for icon_rel in &cfg.bundle.icon {
            let abs = manifest_dir.join(icon_rel);
            assert!(abs.is_file(), "bundled icon missing on disk: {}", abs.display());
        }

        let nsis = cfg
            .bundle
            .windows
            .nsis
            .as_ref()
            .expect("Windows NSIS localization and installMode must be configured");
        assert_eq!(
            nsis.install_mode,
            tauri::utils::config::NSISInstallerMode::CurrentUser,
            "Windows NSIS installer must default to per-user install without UAC prompt"
        );
        let langs = nsis
            .languages
            .as_ref()
            .expect("Windows NSIS languages must be configured");
        for expected_lang in ["English", "SimpChinese", "German"] {
            assert!(
                langs.iter().any(|l| l == expected_lang),
                "NSIS languages missing {expected_lang}: {langs:?}"
            );
        }
    }
}
