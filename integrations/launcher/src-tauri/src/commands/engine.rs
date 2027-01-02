use crate::catalog::launch_replay_managed;
use crate::vera_cli::{
    build_campaign_spawn_ini, build_skirmish_spawn_ini, query_version, run_generate_map,
    run_probe_with_lang, spawn_engine_direct_and_exit, spawn_engine_managed, stop_running_process,
    CampaignLaunchRequest, EngineRunningState, GenerateMapRequest, GeneratedMapResult,
    LaunchResponse, ProbeReport, RawSpawnLaunchRequest, RunningEngine, SkirmishLaunchRequest,
    VeraVersionReport,
};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn vera_version(vera_bin: String) -> Result<VeraVersionReport, String> {
    tauri::async_runtime::spawn_blocking(move || query_version(&vera_bin))
        .await
        .map_err(|e| format!("vera_version worker failed: {e}"))?
}

#[tauri::command]
pub async fn vera_probe(
    vera_bin: String,
    ra2_dir: Option<String>,
    mod_folder: Option<String>,
    map_file: Option<String>,
    lang: Option<String>,
) -> Result<ProbeReport, String> {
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
pub async fn vera_generate_map(req: GenerateMapRequest) -> Result<GeneratedMapResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_generate_map(&req))
        .await
        .map_err(|e| format!("vera_generate_map worker failed: {e}"))?
}

#[tauri::command]
pub fn launch_skirmish(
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
pub fn launch_campaign(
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
pub fn launch_raw_spawn(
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
pub fn launch_vera_game(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    exit_launcher: Option<bool>,
) -> Result<LaunchResponse, String> {
    if exit_launcher == Some(true) {
        return spawn_engine_direct_and_exit(
            &app,
            &running,
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            "VERA20k Menu",
        );
    }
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
pub fn launch_replay(
    app: AppHandle,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    replay_path: String,
    replay_version: Option<u32>,
) -> Result<LaunchResponse, String> {
    launch_replay_managed(
        &app,
        &running,
        &vera_bin,
        &ra2_dir,
        &replay_path,
        replay_version,
    )
}

#[tauri::command]
pub fn get_engine_status(running: State<'_, RunningEngine>) -> Option<EngineRunningState> {
    running.current()
}

#[tauri::command]
pub fn stop_running_engine(running: State<'_, RunningEngine>) -> Result<bool, String> {
    stop_running_process(&running)
}
