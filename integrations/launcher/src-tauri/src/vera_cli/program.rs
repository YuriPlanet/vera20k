//! Windows uses separate installers, a launcher and a game. Only the game
//! implements the launcher's CLI, including its data-independent version check.
use super::VeraVersionReport;
use std::path::Path;

pub(crate) fn require_game_program(exe: &str) -> Result<(), String> {
    if cfg!(windows) {
        windows_version(exe).map(|_| ())
    } else if Path::new(exe).is_file() {
        Ok(())
    } else {
        Err(format!("VERA20k binary not found: {exe}"))
    }
}

const SELECT_GAME: &str = "Select vera20k.exe in the folder where you installed VERA20k.";

fn windows_version(exe: &str) -> Result<VeraVersionReport, String> {
    use std::sync::Mutex;
    use std::time::SystemTime;

    // Do not even pass --probe to an installer, the launcher or the original game.
    let path = Path::new(exe);
    if !path.is_absolute()
        || !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("vera20k.exe"))
    {
        return Err(SELECT_GAME.into());
    }
    let file = path.metadata().map_err(|_| SELECT_GAME)?;
    if !file.is_file() {
        return Err(SELECT_GAME.into());
    }

    // Options, map previews and matches share the same selection. Recheck
    // after an in-place update without spawning a process for every preview.
    struct Verified {
        path: String,
        modified: SystemTime,
        size: u64,
        report: VeraVersionReport,
    }
    static LAST: Mutex<Option<Verified>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let modified = file.modified().ok();
    if let Some(hit) = last.as_ref() {
        if hit.path == exe && Some(hit.modified) == modified && hit.size == file.len() {
            return Ok(hit.report.clone());
        }
    }
    let report = probe_windows_version(exe).ok_or(SELECT_GAME)?;
    *last = modified.map(|modified| Verified {
        path: exe.to_owned(),
        modified,
        size: file.len(),
        report: report.clone(),
    });
    Ok(report)
}

fn probe_windows_version(exe: &str) -> Option<VeraVersionReport> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // A renamed GUI program might never exit. The game prints one short JSON
    // line without reading the game folder, even on a first installation.
    let mut child = super::process::new_headless_command(exe)
        .args(["--probe", "--version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    parse_windows_version(&out.stdout)
}

fn parse_windows_version(stdout: &[u8]) -> Option<VeraVersionReport> {
    let report: VeraVersionReport = serde_json::from_slice(stdout).ok()?;
    let identity = report.build_identity.as_ref()?;
    if identity.package_version.is_empty()
        || identity.network_build.is_empty()
        || report.version != format!("{}:{}", identity.package_version, identity.network_build)
    {
        return None;
    }
    Some(report)
}

/// Ask for --probe --version only. Bare --version starts the GUI on older builds.
pub fn query_version(vera_bin: &str) -> Result<VeraVersionReport, String> {
    if cfg!(windows) {
        return windows_version(vera_bin);
    }
    require_game_program(vera_bin)?;
    let out = super::process::new_headless_command(vera_bin)
        .args(["--probe", "--version"])
        .output()
        .map_err(|e| format!("Failed to run vera20k --probe --version: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "vera20k --probe --version failed: {}",
            stderr.trim()
        ));
    }
    super::process::parse_json_line_as(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_version_needs_the_game_build_identity() {
        for data in [
            "{}",
            r#"{"version":"0.5.3"}"#,
            r#"{"version":"0.5.3:abcdef","build_identity":{}}"#,
            r#"{"version":"0.5.3:abcdef","build_identity":{"package_version":"0.5.3","network_build":"123456"}}"#,
        ] {
            assert!(parse_windows_version(data.as_bytes()).is_none());
        }
        let data = br#"{"version":"0.5.3:abcdef","build_identity":{"package_version":"0.5.3","network_build":"abcdef","target":"windows"}}"#;
        assert_eq!(parse_windows_version(data).unwrap().version, "0.5.3:abcdef");
    }

    #[cfg(unix)]
    #[test]
    fn windows_selection_rejects_other_programs_before_invocation_and_rechecks_changes() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("program-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let log = dir.join("calls");
        let contents = format!(
            r#"#!/bin/sh
echo "$*" >> "{}"
echo '{{"version":"0.5.3:abcd","build_identity":{{"package_version":"0.5.3","network_build":"abcd"}}}}'
"#,
            log.display()
        );
        let check = |name: &str| {
            let exe = dir.join(name);
            fs::write(&exe, &contents).unwrap();
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
            windows_version(exe.to_str().unwrap())
        };
        for file in [
            "RA2.exe",
            "gamemd.exe",
            "VERA20k-Setup.exe",
            "vera20k-desktop-launcher.exe",
            "vera20k.exe.bat",
        ] {
            assert!(check(file).unwrap_err().contains("vera20k.exe"));
        }
        assert!(!log.exists());
        assert_eq!(check("VERA20K.EXE").unwrap().version, "0.5.3:abcd");
        let path = dir.join("VERA20K.EXE");
        assert!(windows_version(path.to_str().unwrap()).is_ok());
        assert_eq!(fs::read_to_string(&log).unwrap(), "--probe --version\n");
        fs::write(&path, "#!/bin/sh\necho '{}'\n").unwrap();
        assert!(windows_version(path.to_str().unwrap()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
