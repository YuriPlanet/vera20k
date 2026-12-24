use crate::lobby_v4::{
    get_remembered_account, LobbyEventsPayload, LobbyManager, LobbySnapshotEvent,
    LobbyStatsResponse, MatchResumeResponse, OnlineMapCatalogResponse, RememberedInfo,
    RoomMapDownloadResult, RoomMapProbeResult, RoomMapUploadResult, SessionStatusEvent,
    SignInRequest,
};
use crate::vera_cli::{LaunchResponse, RunningEngine};
use serde_json::{json, Value};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn lobby_stats(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<LobbyStatsResponse, String> {
    lobby.fetch_health_and_stats(lobby_url.as_deref()).await
}

#[tauri::command]
pub async fn lobby_status(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<SessionStatusEvent, String> {
    Ok(lobby.status(lobby_url.as_deref()).await)
}

#[tauri::command]
pub fn lobby_remembered(lobby_url: Option<String>) -> Option<RememberedInfo> {
    get_remembered_account(lobby_url.as_deref())
}

#[tauri::command]
pub async fn lobby_forget_remembered(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
) -> Result<(), String> {
    lobby.forget_remembered(lobby_url.as_deref()).await
}

#[tauri::command]
pub async fn lobby_sign_in(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    req: SignInRequest,
) -> Result<SessionStatusEvent, String> {
    lobby.sign_in(&app, req).await
}

#[tauri::command]
pub async fn lobby_sign_out(app: AppHandle, lobby: State<'_, LobbyManager>) -> Result<(), String> {
    lobby.explicit_sign_out(&app).await
}

#[tauri::command]
pub async fn lobby_register(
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
pub async fn lobby_verify_account(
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
pub async fn lobby_forgot_password(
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
pub async fn lobby_reset_password(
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
pub async fn lobby_request_delete_code(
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
pub async fn lobby_delete_account(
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
pub async fn lobby_rename_account(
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
pub async fn lobby_send_chat(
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
pub async fn lobby_command(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    operation: String,
    payload: Value,
) -> Result<LobbyEventsPayload, String> {
    lobby.send_command(&app, &operation, payload).await
}

#[tauri::command]
pub async fn lobby_translate(
    lobby: State<'_, LobbyManager>,
    text: String,
    target: String,
) -> Result<Value, String> {
    lobby.translate_text(&text, &target).await
}

#[tauri::command]
pub async fn lobby_refresh_snapshot(
    lobby: State<'_, LobbyManager>,
) -> Result<LobbySnapshotEvent, String> {
    lobby.fetch_snapshot_internal().await
}

#[tauri::command]
pub async fn lobby_leaderboard(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    season: Option<u32>,
) -> Result<Value, String> {
    lobby.fetch_leaderboard(lobby_url.as_deref(), season).await
}

#[tauri::command]
pub async fn lobby_player_profile(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    name: String,
) -> Result<Value, String> {
    lobby.fetch_player_profile(lobby_url.as_deref(), &name).await
}

#[tauri::command]
pub async fn lobby_map_catalog(
    lobby: State<'_, LobbyManager>,
    lobby_url: Option<String>,
    vera_bin: Option<String>,
) -> Result<OnlineMapCatalogResponse, String> {
    lobby
        .fetch_map_catalog(lobby_url.as_deref(), vera_bin.as_deref())
        .await
}

#[tauri::command]
pub async fn lobby_download_map(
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
#[allow(clippy::too_many_arguments)]
pub async fn lobby_watch_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    match_id: String,
    password: Option<String>,
) -> Result<LaunchResponse, String> {
    lobby
        .watch_match(
            &app,
            &running,
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            &match_id,
            password.as_deref(),
        )
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn lobby_create_room(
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
pub async fn lobby_join_room(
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
pub async fn lobby_leave_room(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
) -> Result<LobbyEventsPayload, String> {
    lobby.leave_room(&app).await
}

#[tauri::command]
pub async fn lobby_start_quick_match(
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
pub async fn lobby_cancel_quick_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
) -> Result<LobbyEventsPayload, String> {
    lobby.cancel_quick_match(&app).await
}

#[tauri::command]
pub async fn lobby_join_paired_qm(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    target_room: String,
) -> Result<LobbyEventsPayload, String> {
    lobby.join_paired_quick_match(&app, &target_room).await
}

#[tauri::command]
pub async fn lobby_probe_room_map(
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
pub async fn lobby_upload_room_map(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    map_path: String,
) -> Result<RoomMapUploadResult, String> {
    lobby.upload_room_map(&app, &map_path).await
}

#[tauri::command]
pub async fn lobby_download_room_map(
    lobby: State<'_, LobbyManager>,
    webview: tauri::Webview,
    vera_bin: Option<String>,
    sha256: String,
    file_name: String,
    on_transfer: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<RoomMapDownloadResult, String> {
    let transfer = on_transfer.map(|id| id.channel_on::<_, ()>(webview));
    lobby
        .download_room_map(vera_bin.as_deref(), &sha256, &file_name, || {
            if let Some(channel) = transfer {
                let _ = channel.send(());
            }
        })
        .await
}

#[tauri::command]
pub async fn lobby_resume_match(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    match_id: String,
) -> Result<MatchResumeResponse, String> {
    lobby.resume_match(&app, &match_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn lobby_launch_online_match(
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
            None,
        )
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn lobby_resume_online_match(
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
            Some((&match_id, &pings)),
        )
        .await
}

#[tauri::command]
pub async fn lobby_rejoin_offer(
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
) -> Result<Option<crate::lobby_v4::rejoin::RejoinOffer>, String> {
    if running.busy() {
        return Ok(None);
    }
    Ok(lobby.rejoin_offer().await)
}

#[tauri::command]
pub fn lobby_forget_rejoin(match_id: String) {
    vera20k_util::util::match_rejoin::forget(&crate::lobby_v4::rejoin::directory(), &match_id);
}

#[tauri::command]
pub async fn lobby_rejoin_saved(
    app: AppHandle,
    lobby: State<'_, LobbyManager>,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    match_id: String,
) -> Result<crate::lobby_v4::rejoin::RejoinedGame, String> {
    lobby
        .rejoin_saved(&app, &running, &vera_bin, &ra2_dir, &match_id)
        .await
}
