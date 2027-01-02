use crate::config::{self, DetectedInstall, LauncherConfig};
use crate::deep_link::{DeepLinkAction, PendingDeepLinks};
use crate::diagnostics::{self, DiagnosticsExportRequest, DiagnosticsExportResult};
use crate::discord_rpc::{DiscordPresencePayload, DiscordRpcManager, DiscordRpcStatus};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager, State};

pub(crate) fn resolve_via_existing_ancestor(path: &Path) -> Option<PathBuf> {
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
    // The engine may keep user content in a separate profile. The folder
    // button may create its Mods directory, never arbitrary siblings.
    if resolve_via_existing_ancestor(&config::vera_profile_dir(vera_bin))
        .is_some_and(|profile| resolved_target == profile.join("Mods"))
    {
        return true;
    }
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

#[tauri::command]
pub fn get_config() -> LauncherConfig {
    let mut cfg = config::load_config();
    cfg.restore_mod_choice();
    cfg
}

#[tauri::command]
pub fn save_config(
    cfg: LauncherConfig,
    counts: State<'_, crate::launcher_counts::Counts>,
) -> Result<(), String> {
    counts.save(cfg.share_launcher_counts, || config::save_config(&cfg))
}

#[tauri::command]
pub async fn detect_install(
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
pub fn open_in_file_manager(path: String, create_dir: Option<bool>) -> Result<(), String> {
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
pub async fn export_diagnostics_zip(
    req: DiagnosticsExportRequest,
) -> Result<DiagnosticsExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || diagnostics::export_diagnostics_zip(&req))
        .await
        .map_err(|e| format!("export_diagnostics_zip worker failed: {e}"))?
}

#[tauri::command]
pub async fn configure_discord_rpc(
    enabled: bool,
    app_id: Option<String>,
    rpc: State<'_, DiscordRpcManager>,
) -> Result<DiscordRpcStatus, String> {
    Ok(rpc.configure_async(enabled, app_id).await)
}

#[tauri::command]
pub fn set_discord_presence(
    payload: Option<DiscordPresencePayload>,
    rpc: State<'_, DiscordRpcManager>,
) -> DiscordRpcStatus {
    rpc.set_presence(payload)
}

#[tauri::command]
pub fn get_discord_rpc_status(rpc: State<'_, DiscordRpcManager>) -> DiscordRpcStatus {
    rpc.status()
}

#[tauri::command]
pub fn take_pending_deep_links(pending: State<'_, PendingDeepLinks>) -> Vec<DeepLinkAction> {
    pending.take_all_and_mark_ready()
}

#[tauri::command]
pub fn request_window_attention(app: AppHandle, critical: Option<bool>) -> Result<bool, String> {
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

