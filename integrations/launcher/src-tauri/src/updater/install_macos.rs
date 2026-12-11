use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::AppHandle;

use super::{
    open_downloaded_installer, persist_installed_vera_bin, spawn_unix_relaunch_and_exit,
    writable_folder, InstallApplyResult,
};

fn enclosing_app_bundle(path: &Path) -> Option<PathBuf> {
    if path
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
        || path.starts_with("/Volumes/")
    {
        return None;
    }
    path.ancestors()
        .find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn run_checked(cmd: &mut Command) -> Result<(), String> {
    let prog = cmd.get_program().to_string_lossy().to_string();
    let out = cmd
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run {prog}: {e}"))?;
    if !out.status.success() {
        let detail = String::from_utf8_lossy(&out.stderr);
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            format!("{prog} exited with {}", out.status)
        } else {
            format!("{prog} failed: {detail}")
        });
    }
    Ok(())
}

enum DmgInstallError {
    SignatureInvalid(String),
    Other(String),
}

#[cfg(target_os = "macos")]
fn install_app_from_dmg(
    dmg_path: &Path,
    source_app_name: &str,
    dest_bundle: &Path,
    keep_staging_for_restart: bool,
) -> Result<PathBuf, DmgInstallError> {
    let parent = dest_bundle.parent().ok_or_else(|| {
        DmgInstallError::Other("Destination app bundle has no parent directory.".to_string())
    })?;
    fs::create_dir_all(parent)
        .map_err(|e| DmgInstallError::Other(format!("Cannot create {}: {e}", parent.display())))?;
    if !writable_folder(parent) {
        return Err(DmgInstallError::Other(format!(
            "{} is not writable.",
            parent.display()
        )));
    }

    let staging = parent.join(format!(
        ".{}-update-{}",
        source_app_name.replace(' ', ""),
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| {
        DmgInstallError::Other(format!(
            "Cannot create staging directory {}: {e}",
            staging.display()
        ))
    })?;

    let mount = staging.join("mount");
    fs::create_dir_all(&mount).map_err(|e| {
        DmgInstallError::Other(format!(
            "Cannot create mount point {}: {e}",
            mount.display()
        ))
    })?;

    if let Err(e) = run_checked(
        Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(dmg_path),
    ) {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(e));
    }

    let staged_bundle = staging.join(source_app_name);
    let copy_res = run_checked(
        Command::new("/usr/bin/ditto")
            .arg(mount.join(source_app_name))
            .arg(&staged_bundle),
    );
    let _ = run_checked(
        Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force"])
            .arg(&mount),
    );
    if let Err(e) = copy_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(e));
    }

    if let Err(e) = run_checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&staged_bundle),
    ) {
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::SignatureInvalid(format!(
            "Downloaded app signature check failed: {e}"
        )));
    }

    let backup = staging.join("previous.app");
    let had_existing = dest_bundle.exists();
    if had_existing {
        if let Err(e) = fs::rename(dest_bundle, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(DmgInstallError::Other(format!(
                "Cannot move existing {}: {e}",
                dest_bundle.display()
            )));
        }
    }
    if let Err(e) = fs::rename(&staged_bundle, dest_bundle) {
        if had_existing {
            let _ = fs::rename(&backup, dest_bundle);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(DmgInstallError::Other(format!(
            "Cannot install {}: {e}",
            dest_bundle.display()
        )));
    }

    if !keep_staging_for_restart {
        let _ = fs::remove_dir_all(&staging);
    }
    Ok(staging)
}

pub(super) fn install_engine(
    canon_file: &Path,
    raw_path: &str,
    current_vera_bin: Option<&str>,
) -> Result<InstallApplyResult, String> {
    let existing_bundle = current_vera_bin
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| fs::canonicalize(Path::new(s)).ok())
        .and_then(|p| enclosing_app_bundle(&p))
        .filter(|b| b.parent().is_some_and(writable_folder));

    let dest_bundle = if let Some(bundle) = existing_bundle {
        bundle
    } else if writable_folder(Path::new("/Applications")) {
        PathBuf::from("/Applications/VERA20K.app")
    } else if let Some(home) = dirs::home_dir() {
        home.join("Applications/VERA20K.app")
    } else {
        open_downloaded_installer(raw_path)?;
        return Ok(InstallApplyResult {
            mode: "launched_installer".to_string(),
            installed_bin: None,
        });
    };

    match install_app_from_dmg(canon_file, "VERA20K.app", &dest_bundle, false) {
        Ok(_) => {
            let bin = dest_bundle.join("Contents/MacOS/VERA20K");
            persist_installed_vera_bin(&bin);
            Ok(InstallApplyResult {
                mode: "installed".to_string(),
                installed_bin: Some(bin.to_string_lossy().to_string()),
            })
        }
        Err(DmgInstallError::SignatureInvalid(err)) => Err(err),
        Err(DmgInstallError::Other(reason)) => {
            open_downloaded_installer(raw_path)
                .map_err(|open_err| format!("{reason} ({open_err})"))?;
            Ok(InstallApplyResult {
                mode: "launched_installer".to_string(),
                installed_bin: None,
            })
        }
    }
}

pub(super) fn install_launcher(
    app: &AppHandle,
    canon_file: &Path,
    raw_path: &str,
) -> Result<InstallApplyResult, String> {
    let running_bundle = std::env::current_exe()
        .ok()
        .and_then(|p| fs::canonicalize(p).ok())
        .and_then(|p| enclosing_app_bundle(&p))
        .filter(|b| b.parent().is_some_and(writable_folder));

    if let Some(bundle) = running_bundle {
        match install_app_from_dmg(canon_file, "VERA 20000 LAUNCHER.app", &bundle, true) {
            Ok(staging) => {
                let open_bin = Path::new("/usr/bin/open");
                let dash_dash = Path::new("--");
                if spawn_unix_relaunch_and_exit(
                    app,
                    Some(&staging),
                    open_bin,
                    &[dash_dash, bundle.as_path()],
                ) {
                    return Ok(InstallApplyResult {
                        mode: "restarting".to_string(),
                        installed_bin: None,
                    });
                }
                let _ = fs::remove_dir_all(&staging);
                return Ok(InstallApplyResult {
                    mode: "installed".to_string(),
                    installed_bin: None,
                });
            }
            Err(DmgInstallError::SignatureInvalid(err)) => return Err(err),
            Err(DmgInstallError::Other(reason)) => {
                open_downloaded_installer(raw_path)
                    .map_err(|open_err| format!("{reason} ({open_err})"))?;
                return Ok(InstallApplyResult {
                    mode: "launched_installer".to_string(),
                    installed_bin: None,
                });
            }
        }
    }

    open_downloaded_installer(raw_path)?;
    Ok(InstallApplyResult {
        mode: "launched_installer".to_string(),
        installed_bin: None,
    })
}

pub(super) fn open_installer(canon_file: &Path) -> Result<(), String> {
    Command::new("open")
        .arg("--")
        .arg(canon_file)
        .spawn()
        .map_err(|e| format!("Failed to open installer: {e}"))?;
    Ok(())
}
