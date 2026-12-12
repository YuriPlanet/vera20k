//! Profile data stays with the installed engine. The launcher supplies monitor
//! names and sizes and relays the versioned options request over a pipe.
use super::{process, RunningEngine};
use crate::config::{is_macos_app_bundle_exe, vera_data_dir};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{State, WebviewWindow};

fn config_root(exe: &str) -> PathBuf {
    let path = Path::new(exe);
    let home = vera_data_dir(Some(exe));
    let bin = path.parent().unwrap_or(&home);
    if !is_macos_app_bundle_exe(path) && bin.join("config.toml").is_file() {
        bin.to_path_buf()
    } else if home.is_dir() {
        home
    } else {
        bin.to_path_buf()
    }
}

pub(super) fn probe_command(exe: &str) -> Command {
    let mut cmd = process::new_headless_command(exe);
    if Path::new(exe).is_absolute() {
        cmd.current_dir(config_root(exe));
    }
    cmd
}

/// Preserve the same INI roots and settings directory as the probe. Resolve
/// a relative profile against the original configuration before staging it.
pub(super) fn inherit_profile(exe: &str, generated: &mut String) -> Result<(), String> {
    let root = config_root(exe);
    let source = match std::fs::read_to_string(root.join("config.toml")) {
        Ok(source) => source,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Cannot read engine configuration: {e}")),
    };
    let doc = source
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| "Cannot read engine configuration")?;
    let mut run = generated
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| "Cannot read generated launch configuration")?;
    if let Some(dir) = doc
        .get("paths")
        .and_then(|p| p.get("settings_dir"))
        .and_then(|s| s.as_str())
    {
        let path = root.join(dir);
        let value = path.to_str().ok_or("Unsupported profile path")?;
        run["paths"]["settings_dir"] = toml_edit::value(value);
    }
    if let Some(ini) = doc.get("ini").filter(|item| item.is_table()) {
        run["ini"] = ini.clone();
    }
    *generated = run.to_string();
    Ok(())
}

fn game_options(
    exe: &str,
    retail: &str,
    selected_mod: Option<&str>,
    lang: &str,
    request: &Value,
    running: &RunningEngine,
) -> Result<Value, String> {
    let tag = process::validate_probe_lang(Some(lang))?.ok_or("Missing language")?;
    let payload = serde_json::to_vec(request).map_err(|_| "Invalid options request")?;
    if payload.len() > 262144 {
        return Err("Options request too large".into());
    }
    let mut command = probe_command(exe);
    command.args([
        "--probe",
        "--options",
        "--stdin",
        "--ra2-dir",
        retail,
        "--lang",
        tag,
    ]);
    match selected_mod.filter(|s| !s.trim().is_empty()) {
        Some(folder) => {
            command.args(["--mod", folder]);
        }
        None => {
            command.arg("--no-mod");
        }
    }
    let writing = request
        .get("changes")
        .and_then(Value::as_object)
        .is_some_and(|c| !c.is_empty())
        || request
            .get("bindings")
            .and_then(Value::as_array)
            .is_some_and(|b| !b.is_empty())
        || request["resetKeys"] == true;
    if writing {
        running
            .try_reserve("Saving game options")
            .map_err(|_| "PROFILE_BUSY")?;
    }
    let output = (|| {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let sent = child.stdin.take().expect("piped stdin").write_all(&payload);
        let out = child.wait_with_output()?;
        if out.status.success() {
            sent?;
        }
        Ok::<_, std::io::Error>(out)
    })();
    if writing {
        running.cancel_reservation();
    }
    let out = output.map_err(|e| format!("Game options unavailable: {e}"))?;
    if !out.status.success() {
        let message = String::from_utf8_lossy(&out.stderr);
        if message.contains("unexpected probe argument") && message.contains("--options") {
            return Err("OPTIONS_UNSUPPORTED".into());
        }
        for code in ["PROFILE_CHANGED", "PROFILE_BUSY"] {
            if message.contains(code) {
                return Err(code.into());
            }
        }
        return Err(message
            .lines()
            .next()
            .unwrap_or("Cannot read game options")
            .chars()
            .take(240)
            .collect());
    }
    let response: Value = process::parse_json_line_as(&String::from_utf8_lossy(&out.stdout))?;
    if response["version"] != 1 || !response["rows"].is_array() || !response["revision"].is_string()
    {
        return Err("OPTIONS_UNSUPPORTED".into());
    }
    Ok(response)
}

fn displays(window: &WebviewWindow) -> Vec<Value> {
    let mut monitors = window.available_monitors().unwrap_or_default();
    if let Ok(Some(primary)) = window.primary_monitor() {
        monitors.sort_by_key(|m| m.position() != primary.position());
    }
    monitors
        .iter()
        .filter_map(|m| {
            Some(json!({
                "id":m.name()?, "width":m.size().width, "height":m.size().height,
                "scale":m.scale_factor(),
            }))
        })
        .collect()
}

#[tauri::command]
pub async fn vera_game_options(
    window: WebviewWindow,
    running: State<'_, RunningEngine>,
    vera_bin: String,
    ra2_dir: String,
    mod_folder: Option<String>,
    lang: String,
    mut request: Value,
) -> Result<Value, String> {
    let map = request.as_object_mut().ok_or("Invalid options request")?;
    if map.get("defaultsOnly") != Some(&Value::Bool(true)) {
        map.insert("displays".into(), Value::Array(displays(&window)));
    }
    let running = running.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        game_options(
            &vera_bin,
            &ra2_dir,
            mod_folder.as_deref(),
            &lang,
            &request,
            &running,
        )
    })
    .await
    .map_err(|e| format!("Options worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn options_and_launched_game_keep_the_same_custom_profile() {
        let outer = std::env::temp_dir().join(format!("launcher-options-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outer).unwrap();
        std::fs::write(
            outer.join("config.toml"),
            "[paths]\nsettings_dir='custom profile'\nra2_dir='previous'\n[ini]\nprofile='ra2'\nrules='custom.ini'\n",
        )
        .unwrap();
        let exe = outer.join("game");
        let mut generated = "[paths]\nra2_dir='game files'\n".to_string();
        inherit_profile(exe.to_str().unwrap(), &mut generated).unwrap();
        let parsed = generated.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(parsed["paths"]["ra2_dir"].as_str(), Some("game files"));
        assert_eq!(parsed["ini"]["profile"].as_str(), Some("ra2"));
        assert_eq!(parsed["ini"]["rules"].as_str(), Some("custom.ini"));
        assert_eq!(
            parsed["paths"]["settings_dir"].as_str(),
            outer.join("custom profile").to_str()
        );
        assert_eq!(
            probe_command(exe.to_str().unwrap()).get_current_dir(),
            Some(outer.as_path())
        );
        std::fs::remove_dir_all(outer).unwrap();
    }
    #[test]
    fn options_reservation_does_not_override_running_game() {
        let running = RunningEngine::default();
        running.try_reserve("existing game").unwrap();
        let result = game_options(
            "missing",
            "retail",
            None,
            "en",
            &json!({"changes":{"Score":40}}),
            &running,
        );
        assert_eq!(result, Err("PROFILE_BUSY".into()));
        assert!(running.busy());
        running.cancel_reservation();
        assert!(game_options(
            "missing",
            "retail",
            None,
            "en",
            &json!({"resetKeys":true}),
            &running
        )
        .is_err());
        assert!(!running.busy());
    }
}
