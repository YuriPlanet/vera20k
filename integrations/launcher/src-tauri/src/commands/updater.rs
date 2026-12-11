use crate::updater::{
    self, DownloadState, InstallApplyResult, InstallerDownloadResult, UpdateCheckResult,
};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn check_updates(
    current_engine_version: Option<String>,
) -> Result<UpdateCheckResult, String> {
    updater::check_all_updates(current_engine_version).await
}

#[tauri::command]
pub async fn download_engine_installer(
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    updater::download_verified_engine_installer(&app, dl_state.inner()).await
}

#[tauri::command]
pub async fn download_launcher_installer(
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    updater::download_verified_launcher_installer(&app, dl_state.inner()).await
}

#[tauri::command]
pub fn cancel_engine_download(dl_state: State<'_, DownloadState>) -> Result<(), String> {
    dl_state.request_cancel();
    Ok(())
}

#[tauri::command]
pub async fn install_engine_installer(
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
pub async fn install_launcher_installer(
    app: AppHandle,
    path: String,
) -> Result<InstallApplyResult, String> {
    tauri::async_runtime::spawn_blocking(move || updater::install_downloaded_launcher(&app, &path))
        .await
        .map_err(|e| format!("install_launcher_installer worker failed: {e}"))?
}

#[tauri::command]
pub fn open_downloaded_installer(path: String) -> Result<(), String> {
    updater::open_downloaded_installer(&path)
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    updater::open_external_url(&url)
}
