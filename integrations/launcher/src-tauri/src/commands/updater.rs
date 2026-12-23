use crate::launcher_counts::{Component, Counts};
use crate::updater::{
    self, DownloadState, InstallApplyResult, InstallerDownloadResult, UpdateCheckResult,
};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn check_updates(
    counts: State<'_, Counts>,
    current_engine_version: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let result = updater::check_all_updates(current_engine_version).await;
    counts.checked(&result);
    result
}

#[tauri::command]
pub async fn download_engine_installer(
    counts: State<'_, Counts>,
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    let result = updater::download_verified_engine_installer(&app, dl_state.inner()).await;
    counts.downloaded(Component::Engine, &result);
    result
}

#[tauri::command]
pub async fn download_launcher_installer(
    counts: State<'_, Counts>,
    app: AppHandle,
    dl_state: State<'_, DownloadState>,
) -> Result<InstallerDownloadResult, String> {
    let result = updater::download_verified_launcher_installer(&app, dl_state.inner()).await;
    counts.downloaded(Component::Launcher, &result);
    result
}

#[tauri::command]
pub fn cancel_engine_download(dl_state: State<'_, DownloadState>) -> Result<(), String> {
    dl_state.request_cancel();
    Ok(())
}

#[tauri::command]
pub async fn install_engine_installer(
    counts: State<'_, Counts>,
    path: String,
    vera_bin: Option<String>,
    ra2_dir: Option<String>,
) -> Result<InstallApplyResult, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        updater::install_downloaded_engine(&path, vera_bin.as_deref(), ra2_dir.as_deref())
    })
    .await
    .map_err(|e| format!("install_engine_installer worker failed: {e}"))?;
    counts.applied(Component::Engine, &result);
    result
}

#[tauri::command]
pub async fn install_launcher_installer(
    counts: State<'_, Counts>,
    app: AppHandle,
    path: String,
) -> Result<InstallApplyResult, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        updater::install_downloaded_launcher(&app, &path)
    })
    .await
    .map_err(|e| format!("install_launcher_installer worker failed: {e}"))?;
    counts.applied(Component::Launcher, &result);
    result
}

#[tauri::command]
pub fn open_downloaded_installer(counts: State<'_, Counts>, path: String) -> Result<(), String> {
    // The engine updater can hand off to the OS after an automatic apply
    // failure. Both stages matter and neither proves installation.
    let result = updater::open_downloaded_installer(&path);
    if result.is_ok() {
        counts.engine_handoff();
    }
    result
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    updater::open_external_url(&url)
}
