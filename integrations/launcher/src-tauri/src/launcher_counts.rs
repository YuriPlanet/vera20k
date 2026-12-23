//! Optional launcher counters. No event queue, identifier, error text, version,
//! paths, or access to the user's lobby connection or custom server.
use crate::updater::{InstallApplyResult, InstallerDownloadResult, UpdateCheckResult};
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy)]
pub(crate) enum Component {
    Engine,
    Launcher,
}

impl Component {
    fn name(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Launcher => "launcher",
        }
    }
}

pub(crate) struct Counts(Arc<Mutex<bool>>);

impl Counts {
    pub(crate) fn new(enabled: bool) -> Self {
        Self(Arc::new(Mutex::new(enabled)))
    }

    // Only enable after saving. A failed opt-out must still stop new sends
    // for the running process.
    pub(crate) fn save(
        &self,
        enabled: bool,
        write: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut consent = self.0.lock().map_err(|_| "Settings unavailable")?;
        let result = write();
        *consent = enabled && result.is_ok();
        result
    }

    pub(crate) fn opened(&self) {
        self.send(None, "opened");
    }

    pub(crate) fn online_exit(
        &self,
        stopped: bool,
        failed: bool,
        disconnected: bool,
        status: Option<ExitStatus>,
    ) {
        self.send(None, exit_event(stopped, failed, disconnected, status));
    }

    pub(crate) fn checked(&self, result: &Result<UpdateCheckResult, String>) {
        let Ok(check) = result else {
            self.send(None, "check_failed");
            return;
        };
        if check.engine.error.is_some() || check.launcher.error.is_some() {
            self.send(None, "check_failed");
        } else {
            self.send(None, "checked");
        }
        if check.engine.update_available && check.engine.verified {
            self.send(Some(Component::Engine), "offer");
        }
        if check.launcher.update_available && check.launcher.verified {
            self.send(Some(Component::Launcher), "offer");
        }
    }

    pub(crate) fn downloaded(
        &self,
        component: Component,
        result: &Result<InstallerDownloadResult, String>,
    ) {
        self.send(
            Some(component),
            download_event(result.as_ref().err().map(String::as_str)),
        );
    }

    pub(crate) fn applied(
        &self,
        component: Component,
        result: &Result<InstallApplyResult, String>,
    ) {
        self.send(
            Some(component),
            apply_event(result.as_ref().ok().map(|r| r.mode.as_str())),
        );
    }

    pub(crate) fn engine_handoff(&self) {
        self.send(Some(Component::Engine), "handoff");
    }

    fn send(&self, component: Option<Component>, outcome: &'static str) {
        if !self.0.try_lock().is_ok_and(|enabled| *enabled) {
            return;
        }
        let consent = self.0.clone();
        tauri::async_runtime::spawn(async move {
            // Reuse a dedicated connection when possible. A launcher restart
            // can still interrupt delivery and must never wait for the counter.
            static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
            let client = match CLIENT.get() {
                Some(client) => client,
                None => {
                    let Ok(client) = reqwest::Client::builder()
                        .timeout(Duration::from_secs(3))
                        .redirect(reqwest::redirect::Policy::none())
                        .retry(reqwest::retry::never())
                        .build()
                    else {
                        return;
                    };
                    CLIENT.get_or_init(|| client)
                }
            };
            if consent.try_lock().is_ok_and(|enabled| *enabled) {
                let _ = event_request(client, component, outcome).send().await;
            }
        });
    }
}

fn event_request(
    client: &reqwest::Client,
    component: Option<Component>,
    outcome: &'static str,
) -> reqwest::RequestBuilder {
    let event = match component {
        Some(component) => format!("{}_{outcome}", component.name()),
        None => outcome.to_string(),
    };
    client
        .post("https://lobby.vera20k.org/v1/launcher-metrics")
        .header("x-vera-event", event)
}

// A generic failure includes controlled errors. Count only known fatal process
// statuses separately, without sending the code, a log, or a crash dump.
fn fatal_exit(status: ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        matches!(
            status.signal(),
            Some(libc::SIGABRT | libc::SIGBUS | libc::SIGFPE | libc::SIGILL | libc::SIGSEGV)
        )
    }
    #[cfg(windows)]
    {
        // Access violation, illegal instruction, integer divide by zero,
        // stack overflow or fail-fast termination.
        matches!(
            status.code().map(|code| code as u32),
            Some(0xc0000005 | 0xc000001d | 0xc0000094 | 0xc00000fd | 0xc0000409)
        )
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = status;
        false
    }
}

fn exit_event(
    stopped: bool,
    failed: bool,
    disconnected: bool,
    status: Option<ExitStatus>,
) -> &'static str {
    if stopped {
        "online_stopped"
    } else if status.is_some_and(fatal_exit) {
        "online_crash"
    } else if failed {
        "online_failed"
    } else if disconnected {
        "online_disconnected"
    } else {
        "online_normal"
    }
}

fn download_event(error: Option<&str>) -> &'static str {
    match error {
        None => "verified",
        Some("Download cancelled.") => "cancelled",
        Some(_) => "download_failed",
    }
}

fn apply_event(mode: Option<&str>) -> &'static str {
    match mode {
        Some("installed") => "installed",
        Some("launched_installer" | "restarting") => "handoff",
        _ => "apply_failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_counts_have_only_the_fixed_event_header() {
        let client = reqwest::Client::new();
        for (component, outcome, event) in [
            (None, "online_crash", "online_crash"),
            (Some(Component::Engine), "verified", "engine_verified"),
            (Some(Component::Launcher), "handoff", "launcher_handoff"),
        ] {
            let request = event_request(&client, component, outcome).build().unwrap();
            assert_eq!(request.method(), reqwest::Method::POST);
            assert_eq!(
                request.url().as_str(),
                "https://lobby.vera20k.org/v1/launcher-metrics"
            );
            assert!(request.body().is_none());
            assert_eq!(request.headers().len(), 1);
            assert_eq!(request.headers()["x-vera-event"], event);
        }
    }

    #[test]
    fn launcher_counts_respect_legacy_settings_and_failed_writes() {
        let c = Counts::new(crate::config::LauncherConfig::default().share_launcher_counts);
        assert!(!*c.0.lock().unwrap());
        c.opened();
        assert!(c.save(true, || Err("unavailable".into())).is_err());
        assert!(!*c.0.lock().unwrap());
        c.save(true, || Ok(())).unwrap();
        assert!(*c.0.lock().unwrap());
        assert!(c.save(false, || Err("unavailable".into())).is_err());
        assert!(!*c.0.lock().unwrap());
    }

    #[test]
    fn launcher_counts_keep_stops_and_disconnects_separate() {
        assert_eq!(exit_event(true, true, true, None), "online_stopped");
        assert_eq!(exit_event(false, true, false, None), "online_failed");
        assert_eq!(exit_event(false, false, true, None), "online_disconnected");
        assert_eq!(exit_event(false, false, false, None), "online_normal");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn launcher_counts_distinguish_fatal_exits_from_errors_and_stops() {
        #[cfg(unix)]
        let (crash, other) = {
            use std::os::unix::process::ExitStatusExt;
            (
                ExitStatus::from_raw(libc::SIGSEGV),
                ExitStatus::from_raw(libc::SIGTERM),
            )
        };
        #[cfg(windows)]
        let (crash, other) = {
            use std::os::windows::process::ExitStatusExt;
            (ExitStatus::from_raw(0xc0000005), ExitStatus::from_raw(1))
        };
        assert_eq!(exit_event(false, true, false, Some(crash)), "online_crash");
        assert_eq!(exit_event(true, true, false, Some(crash)), "online_stopped");
        assert_eq!(exit_event(false, true, false, Some(other)), "online_failed");
    }

    #[test]
    fn launcher_counts_only_claim_explicit_installation() {
        assert_eq!(apply_event(Some("installed")), "installed");
        assert_eq!(apply_event(Some("restarting")), "handoff");
        assert_eq!(apply_event(Some("launched_installer")), "handoff");
        assert_eq!(apply_event(None), "apply_failed");
        assert_eq!(apply_event(Some("unknown")), "apply_failed");
        assert_eq!(download_event(None), "verified");
        assert_eq!(download_event(Some("Download cancelled.")), "cancelled");
        assert_eq!(download_event(Some("arbitrary message")), "download_failed");
    }
}
