use crate::config::{self, app_data_dir};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use tauri::AppHandle;

use super::{
    open_downloaded_installer, persist_installed_vera_bin, writable_folder, InstallApplyResult,
};

const VERA_INNO_APP_ID: &[u8] = b"{9C9BFC32-A7B8-48ED-A428-72333354BDDB}";

fn is_vera_inno_install_folder(folder: &Path) -> bool {
    let mut header = [0u8; 64 + 128];
    let read =
        File::open(folder.join("unins000.dat")).and_then(|mut f| f.read_exact(&mut header));
    read.is_ok()
        && header.starts_with(b"Inno Setup Uninstall Log (b)")
        && header[64..].split(|&b| b == 0).next() == Some(VERA_INNO_APP_ID)
}

pub(super) fn install_engine(
    canon_file: &Path,
    raw_path: &str,
    current_vera_bin: Option<&str>,
    current_ra2_dir: Option<&str>,
) -> Result<InstallApplyResult, String> {
    let s = canon_file.to_string_lossy();
    let setup = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
    let existing_folder = current_vera_bin
        .filter(|p| !p.trim().is_empty())
        .and_then(|p| Path::new(p).parent())
        .filter(|dir| is_vera_inno_install_folder(dir) && writable_folder(dir))
        .map(Path::to_path_buf);
    let valid_ra2 = current_ra2_dir
        .filter(|p| !p.trim().is_empty() && config::is_valid_ra2_dir(Path::new(p)));

    if existing_folder.is_some() || valid_ra2.is_some() {
        let target_dir = existing_folder.unwrap_or_else(|| {
            dirs::data_local_dir()
                .unwrap_or_else(app_data_dir)
                .join("Programs")
                .join("VERA20K")
        });
        let mut cmd = Command::new(&setup);
        cmd.args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
        ]);
        cmd.arg(format!("/DIR={}", target_dir.display()));
        if let Some(ra2) = valid_ra2 {
            cmd.arg(format!("/GAMEDIR={ra2}"));
        }
        if cmd.status().is_ok_and(|s| s.success()) {
            let exe = target_dir.join("vera20k.exe");
            if exe.is_file() {
                persist_installed_vera_bin(&exe);
                return Ok(InstallApplyResult {
                    mode: "installed".to_string(),
                    installed_bin: Some(exe.to_string_lossy().to_string()),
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

pub(super) fn install_launcher(
    app: &AppHandle,
    canon_file: &Path,
) -> Result<InstallApplyResult, String> {
    let s = canon_file.to_string_lossy();
    let setup = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
    Command::new(&setup)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map_err(|e| format!("Failed to start launcher updater: {e}"))?;
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        handle.exit(0);
    });
    Ok(InstallApplyResult {
        mode: "restarting".to_string(),
        installed_bin: None,
    })
}

pub(super) fn open_installer(canon_file: &Path, lower_name: &str) -> Result<(), String> {
    let s = canon_file.to_string_lossy();
    let normalized = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('/', "\\");
    if lower_name.ends_with(".msi") {
        Command::new("msiexec")
            .args(["/i", &normalized])
            .spawn()
            .map_err(|e| format!("Failed to launch MSI installer: {e}"))?;
    } else {
        Command::new(&normalized)
            .spawn()
            .map_err(|e| format!("Failed to launch installer: {e}"))?;
    }
    Ok(())
}
