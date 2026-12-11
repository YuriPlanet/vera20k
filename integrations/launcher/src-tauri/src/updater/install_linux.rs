use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::AppHandle;

use super::{
    open_downloaded_installer, persist_installed_vera_bin, spawn_unix_relaunch_and_exit,
    writable_folder, InstallApplyResult,
};

pub(super) fn install_engine(
    canon_file: &Path,
    lower_name: &str,
    current_vera_bin: Option<&str>,
) -> Result<InstallApplyResult, String> {
    if !lower_name.ends_with(".appimage") {
        return Err("Expected a Linux .AppImage for the VERA20k engine.".to_string());
    }
    let existing_appimage = current_vera_bin
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("AppImage"))
                && p.parent().is_some_and(writable_folder)
        });

    let dest = if let Some(existing) = existing_appimage {
        existing
    } else {
        let home = dirs::home_dir()
            .ok_or_else(|| "Cannot locate home directory for ~/Applications.".to_string())?;
        let apps = home.join("Applications");
        fs::create_dir_all(&apps)
            .map_err(|e| format!("Failed to create {}: {e}", apps.display()))?;
        apps.join("VERA20K.AppImage")
    };

    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("VERA20K.AppImage");
    let staged = dest.with_file_name(format!(".{file_name}.update-{}", std::process::id()));
    fs::copy(canon_file, &staged)
        .map_err(|e| format!("Failed staging AppImage {}: {e}", staged.display()))?;
    let finalize = (|| -> Result<(), String> {
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Failed setting executable permission: {e}"))?;
        File::open(&staged)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("Failed syncing AppImage to disk: {e}"))?;
        fs::rename(&staged, &dest)
            .map_err(|e| format!("Failed moving AppImage to {}: {e}", dest.display()))?;
        Ok(())
    })();
    if let Err(e) = finalize {
        let _ = fs::remove_file(&staged);
        return Err(e);
    }

    persist_installed_vera_bin(&dest);
    Ok(InstallApplyResult {
        mode: "installed".to_string(),
        installed_bin: Some(dest.to_string_lossy().to_string()),
    })
}

pub(super) fn install_launcher(
    app: &AppHandle,
    canon_file: &Path,
    lower_name: &str,
    raw_path: &str,
) -> Result<InstallApplyResult, String> {
    if lower_name.ends_with(".deb") {
        let has_tool = |bin: &str| {
            std::env::var_os("PATH").is_some_and(|paths| {
                std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
            })
        };
        if has_tool("pkexec") && has_tool("apt-get") {
            match Command::new("pkexec")
                .args([
                    "/usr/bin/env",
                    "DEBIAN_FRONTEND=noninteractive",
                    "apt-get",
                    "install",
                    "-y",
                    "--allow-downgrades",
                ])
                .arg(canon_file)
                .stdin(std::process::Stdio::null())
                .output()
            {
                Ok(out) if out.status.success() => {
                    let installed_exe = Path::new("/usr/bin/vera20k-desktop-launcher");
                    if installed_exe.is_file()
                        && spawn_unix_relaunch_and_exit(app, None, installed_exe, &[])
                    {
                        return Ok(InstallApplyResult {
                            mode: "restarting".to_string(),
                            installed_bin: None,
                        });
                    }
                    return Ok(InstallApplyResult {
                        mode: "installed".to_string(),
                        installed_bin: None,
                    });
                }
                Ok(out) if matches!(out.status.code(), Some(126 | 127)) => {
                    return Err("Administrator authorization was cancelled.".to_string());
                }
                Ok(out) => {
                    let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    if Command::new("xdg-open").arg(canon_file).spawn().is_ok() {
                        return Ok(InstallApplyResult {
                            mode: "launched_installer".to_string(),
                            installed_bin: None,
                        });
                    }
                    return Err(if detail.is_empty() {
                        format!("Package installation failed ({}).", out.status)
                    } else {
                        format!("Package installation failed: {detail}")
                    });
                }
                Err(_) => {}
            }
        }
        if Command::new("xdg-open").arg(canon_file).spawn().is_ok() {
            return Ok(InstallApplyResult {
                mode: "launched_installer".to_string(),
                installed_bin: None,
            });
        }
    }

    open_downloaded_installer(raw_path)?;
    Ok(InstallApplyResult {
        mode: "launched_installer".to_string(),
        installed_bin: None,
    })
}

pub(super) fn open_installer(
    canon_file: &Path,
    lower_name: &str,
    dl_dir: &Path,
) -> Result<(), String> {
    let canon_dir = fs::canonicalize(dl_dir).unwrap_or_else(|_| dl_dir.to_path_buf());
    if lower_name.ends_with(".appimage") {
        if let Ok(meta) = fs::metadata(canon_file) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o100);
            let _ = fs::set_permissions(canon_file, perms);
        }
    } else if lower_name.ends_with(".deb")
        && Command::new("xdg-open").arg(canon_file).spawn().is_ok()
    {
        return Ok(());
    }
    let parent = canon_file.parent().unwrap_or(canon_dir.as_path());
    Command::new("xdg-open")
        .arg(parent)
        .spawn()
        .map_err(|e| format!("Failed to reveal installer: {e}"))?;
    Ok(())
}
