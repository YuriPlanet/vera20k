//! Profile data stays with the installed engine. The launcher supplies monitor
//! names and sizes and relays the versioned options request over a pipe.
use super::{process, RunningEngine};
use crate::config::vera_config_root;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tauri::{State, WebviewWindow};

pub(super) fn probe_command(exe: &str) -> Command {
    let mut cmd = process::new_headless_command(exe);
    let root = vera_config_root(Some(exe));
    if Path::new(exe).is_absolute() && root.is_dir() {
        cmd.current_dir(&root);
    }
    cmd.env("VERA20K_SETTINGS_DIR", root);
    cmd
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
        super::require_game_program(exe).map_err(std::io::Error::other)?;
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
        let profile = outer.join("VERA.INI");
        let text = "[Paths]\nSettingsDir=custom profile\n";
        std::fs::write(&profile, text).unwrap();
        let executable = outer.join("game");
        let exe = executable.to_str().unwrap();
        let probe = probe_command(exe);
        let mut game = Command::new(exe);
        super::super::game_directory(&mut game, exe, "retail");
        for command in [&probe, &game] {
            let root = command.get_envs()
                .find(|(key, _)| *key == "VERA20K_SETTINGS_DIR")
                .and_then(|(_, value)| value);
            assert_eq!(root, Some(outer.as_os_str()));
        }
        assert_eq!(probe.get_current_dir(), Some(outer.as_path()));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), text);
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
