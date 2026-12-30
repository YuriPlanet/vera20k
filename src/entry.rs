//! Process start-up shared by the desktop binary and the Android library.
//!
//! `main.rs` keeps the CLI-only switches (replay verification, data check and
//! the spawn probe), then hands the rest here. Android never runs `main`: the
//! cdylib's `android_main` reaches the same start-up through [`run_with_loop`],
//! which takes an event loop already bound to the activity (Android builds the
//! event loop from an `AndroidApp`, which only the JNI-facing crate owns).
//!
//! Both paths must stay in step: whatever a platform needs before the first
//! window (working directory, logging, panic reporting) belongs here, not in
//! `main.rs`, or Android silently skips it.

#[cfg(target_os = "android")]
use anyhow::Context;
use anyhow::Result;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use winit::event_loop::EventLoop;

use crate::app::frontend::launch::{AppLaunchMode, parse_launch_args};
use crate::app::restart;

static STARTUP_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether startup was refused because another VERA20k copy owns `ra2.lock`.
pub fn startup_refused() -> bool {
    STARTUP_REFUSED.load(std::sync::atomic::Ordering::Acquire)
}

/// Open the file logger, fall back to stderr, and install the panic hook.
///
/// Returns the log file path when a file logger opened. A platform without a
/// writable working directory still gets diagnostics on stderr. When another
/// main game copy owns `logs/ra2.lock`, startup is refused: the existing
/// window is raised on Windows and callers exit non-zero without opening logs.
pub fn init_logging() -> Option<PathBuf> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    init_logging_with_args(&args)
}

/// [`init_logging`] with the already filtered command line: desktop `main`
/// removed `--settings-dir` and `--diagnostic` before calling it, so the
/// interactive check below sees the same launch arguments as the game.
pub fn init_logging_with_args(args: &[OsString]) -> Option<PathBuf> {
    // The panic hook below is installed before the event loop exists, so mark
    // the launcher thread and enable player-facing dialogs up front: an early
    // startup panic must not be mistaken for a recoverable worker panic.
    let interactive = is_interactive_invocation(args);
    crate::app::system_dialog::mark_main_thread();
    if interactive {
        crate::app::system_dialog::enable_fatal_messages();
        crate::i18n::init(None, None);
    }
    // Main already resolved `--diagnostic`; this also covers Android and any
    // other entry that reaches logging through the environment.
    crate::util::diagnostics::configure_from_env_or_cli(false);
    // A hidden map-picture run, which the menus start while the game is
    // running, keeps its own log beside the game's.
    let is_map_picture = crate::app::map_picture::is_invocation(args.iter().cloned());
    let name = if is_map_picture { "map-picture" } else { "ra2" };
    // Capture harnesses are automation-only and stay ungated so parallel
    // captures can run (docs/en/spawn.md). Map-picture is likewise a helper
    // of the running game, not a second main game.
    let is_capture = args.iter().any(|arg| {
        arg.to_str().is_some_and(|arg| {
            arg == "--shell-capture" || arg == "--tactical-capture" || arg == "--replay-video"
        })
    });
    let take_instance_lock = name == "ra2" && !is_capture;
    let mut panic_hook_installed = false;
    let mut on_session_ready = |path: &Path| {
        crate::util::logging::install_panic_hook(
            Some(path),
            Some(crate::app::system_dialog::report_panic),
        );
        panic_hook_installed = true;
        crate::util::crash::install_native_handlers(interactive);
        crate::util::observability::start_watchdog();
        crate::util::crash::breadcrumb("startup/capture_ready", 0);
    };
    let log_path = match crate::util::logging::init_file_logger(
        name,
        take_instance_lock,
        &mut on_session_ready,
    ) {
        Ok(path) => {
            eprintln!("Logging to {}", path.display());
            Some(path)
        }
        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
            STARTUP_REFUSED.store(true, std::sync::atomic::Ordering::Release);
            eprintln!("VERA20k is already running");
            crate::util::single_instance::raise_existing_window(crate::app::WINDOW_TITLE);
            if interactive {
                crate::i18n::init(None, None);
                crate::app::system_dialog::report_already_running();
            }
            return None;
        }
        Err(err) => {
            eprintln!("Failed to initialize file logger: {err}");
            let _ = crate::util::logging::init_stderr_logger("info");
            if !panic_hook_installed {
                crate::util::logging::install_panic_hook(
                    None,
                    Some(crate::app::system_dialog::report_panic),
                );
            }
            None
        }
    };

    log_path
}

/// The start-up banner: build identity, compiled capabilities, log location.
pub fn log_banner(log_path: Option<&Path>) {
    log::info!(
        "VERA20k {} starting ({}/{})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    // The build two games must share to play together. A release's
    // downloads.yml reads this line from its Linux program for latest.json,
    // and the release's Linux test checks it (docs/en/Networking.md, "Build
    // check").
    log::info!("Multiplayer build: {}", crate::app::network_build_version());
    log::info!(
        "Phobos support compiled in: {}",
        crate::rules::PHOBOS_ENABLED
    );
    log::info!("NPatch support: in every build, from the game's data");
    if let Some(path) = log_path {
        log::info!("Log file: {}", path.display());
    }
}

/// Adopt the platform's writable data directory and make it the working
/// directory.
///
/// Android starts every process in `/` with no writable home, so its cdylib
/// calls this before logging opens `logs/`. Everything below that resolves a
/// relative or per-user path — the log directory, `VERA.INI`,
/// saves and replays — then lands somewhere writable, and the settings folder
/// resolves to this same directory rather than to a `HOME` that does not exist.
#[cfg(target_os = "android")]
pub fn adopt_android_data_dir(dir: &Path) -> Result<()> {
    crate::util::platform_dir::set(dir.to_path_buf());
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create the Android data directory {}", dir.display()))?;
    std::env::set_current_dir(dir)
        .with_context(|| format!("enter the Android data directory {}", dir.display()))?;
    Ok(())
}

/// Run one of the launcher's headless commands (`--version`, `--probe ...`,
/// `--generate-map ...`; docs/en/spawn.md) inside an Android process that never
/// ran `android_main`, such as a launcher shell. `args` are the desktop
/// command line without the program name and `work_dir` is the directory the
/// desktop command would run in: `VERA.INI` is read from it.
///
/// Returns the JSON line the desktop command prints on stdout, or the message
/// it prints on stderr. No window, event loop, logger or `process::exit`.
/// The working directory and the settings folder are process-wide: the first
/// `work_dir` of the process becomes the settings folder for good
/// (`platform_dir::set`), so a caller passes the same directory every time.
/// Calls are serialized because they move the working directory.
#[cfg(target_os = "android")]
pub fn run_headless_android(args: Vec<OsString>, work_dir: &Path) -> Result<String, String> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::sim::parallel::start_worker_pool();
    {
        let refs: Vec<_> = args.iter().map(OsString::as_os_str).collect();
        crate::util::ra2_launch::configure(&refs);
    }
    adopt_android_data_dir(work_dir).map_err(|error| format!("{error:#}"))?;
    match crate::app::frontend::launch::headless_command(args) {
        Some(result) => result.map_err(|error| format!("{error:#}")),
        None => Err("not a headless command: expected --version, --probe or --generate-map".into()),
    }
}

/// How a run ended: the process status and the fresh start it asked for.
pub struct RunEnd {
    /// The process exit status: 0, or a `-SPAWN` launch's result status.
    status: i32,
    /// The fresh start the Mods page or the edition switch asked for
    /// (`app::restart`); [`finish`] starts it once this copy is gone.
    restart: Option<restart::Restart>,
}

impl RunEnd {
    /// A run that leaves with `status` and starts nothing after it.
    fn status(status: i32) -> Self {
        Self {
            status,
            restart: None,
        }
    }
}

/// Desktop start-up: parse the process arguments, then drive a fresh event loop.
///
/// Returns how the run ended, for [`finish`].
pub fn run(app_bundle: bool) -> Result<RunEnd> {
    run_with_args(app_bundle, std::env::args_os().skip(1))
}

pub fn run_with_args(app_bundle: bool, args: impl IntoIterator<Item = OsString>) -> Result<RunEnd> {
    crate::app::startup_timing::begin();
    let (open_replays, args) = restart::take_open_replays(args.into_iter().collect());
    let (mod_switch, args) = crate::app::mods::take_switch(args)?;
    let from_replay_list = args.iter().any(|arg| arg == restart::FROM_REPLAY_LIST);
    let launch_mode = match parse_launch_args(args) {
        Ok(launch_mode) => launch_mode,
        // The recording changed since the Replays page checked it.
        Err(error) if from_replay_list => {
            log::error!("The recording did not start: {error:#}");
            return Ok(RunEnd {
                status: 0,
                restart: Some(restart::Restart::ReplayList {
                    problem: Some(format!("{error:#}")),
                }),
            });
        }
        Err(error) => return Err(error),
    };

    // Help and an invalid switch must work without a display server or an OS
    // event loop, including when called from a non-main thread by a headless
    // command-line tool.
    if let AppLaunchMode::Exit(exit) = launch_mode {
        return Ok(RunEnd::status(print_exit(exit)));
    }

    // gamemd's 1 ms Windows timer period, until the event loop returns.
    let _wall_clock_period = crate::app::match_runtime::frame_pacer::WallClockPeriod::hold();

    // Create the OS event loop. This drives the entire application:
    // window events, input, redraws, lifecycle events.
    let mut builder = EventLoop::builder();
    // A `-SPAWN` or `--replay` test run with its opt-in invisible window
    // (tools/spawn/README.md)
    // and a hidden map-picture run also stay out of the Dock and menu bar.
    #[cfg(target_os = "macos")]
    if matches!(&launch_mode, AppLaunchMode::MapPicture(_))
        || matches!(
            &launch_mode,
            AppLaunchMode::Spawn(_) | AppLaunchMode::Replay(_)
        ) && crate::app::App::spawn_hidden_window_requested()
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Prohibited);
    }
    #[cfg(all(target_os = "macos", feature = "video"))]
    if matches!(&launch_mode, AppLaunchMode::ReplayVideo(_)) {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Prohibited);
    }
    let event_loop: EventLoop<()> = builder.build()?;
    // No desktop code reads device events (raw input: `DeviceEvent::MouseMotion` and the
    // like; only the browser's Lock Cursor does, src/web.rs). winit's default delivers them
    // while focused, and on Windows that registers raw mouse input: a mouse polling at 1000 Hz
    // then keeps the message queue from ever draining, and the event loop never reaches
    // `about_to_wait`, where frames and ticks run. Moving the mouse over a match dropped it
    // from 62 FPS and 63 ticks a second to 9 and 0. Without raw input it stays at 62 and 63.
    event_loop.listen_device_events(winit::event_loop::DeviceEvents::Never);

    run_with(
        launch_mode,
        app_bundle,
        event_loop,
        mod_switch,
        open_replays,
    )
}

/// Both exits leave through the same WinMain shutdown (`0x006BE0EB`), which
/// returns 1.
fn print_exit(exit: crate::app::frontend::startup_options::StartupExit) -> i32 {
    let text = crate::app::frontend::startup_options::exit_text(exit);
    if exit == crate::app::frontend::startup_options::StartupExit::InvalidSwitch {
        log::warn!(
            "Invalid option switch: an -X switch had something other than Q after it, so the game did not start."
        );
    }
    println!("{text}");
    1
}

/// Shared start-up once an event loop exists.
///
/// Android passes a loop built from its `AndroidApp`; the desktop passes the one
/// [`run`] built. Everything after this point is platform-neutral. Returns the
/// process exit status: Android starts and ends an app by its own rules, so a
/// fresh start the run asked for is not made.
pub fn run_with_loop(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
) -> Result<i32> {
    crate::app::startup_timing::begin();
    run_with(launch_mode, app_bundle, event_loop, None, None).map(|end| end.status)
}

/// [`run_with_loop`] for a launcher that hands over an entry, such as an
/// Android shortcut's `mod:<folder>` (`app::mods::launch_entry_switch`).
pub fn run_with_loop_and_entry(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
    entry: Option<&str>,
) -> Result<i32> {
    crate::app::startup_timing::begin();
    let mod_switch = entry.and_then(crate::app::mods::launch_entry_switch);
    run_with(launch_mode, app_bundle, event_loop, mod_switch, None).map(|end| end.status)
}

/// Whether these process arguments would open an interactive game window, so
/// a single-instance refusal may show a dialog instead of only stderr.
fn is_interactive_invocation(args: &[OsString]) -> bool {
    // Not by parsing: that would read the whole replay, only to read it again
    // for playback. A player is watching if the Replays page started it.
    if args.first().is_some_and(|arg| arg == "--replay") {
        return args.iter().any(|arg| arg == restart::FROM_REPLAY_LIST);
    }
    let (_, args) = restart::take_open_replays(args.to_vec());
    let Ok((_, args)) = crate::app::mods::take_switch(args) else {
        return false;
    };
    matches!(parse_launch_args(args), Ok(AppLaunchMode::Interactive(_)))
}

fn should_mark_session_clean(armed: bool, panicking: bool) -> bool {
    armed && !panicking
}

/// Marks the current crash-logging session clean on every ordinary return,
/// including early errors after logging opened (for example a malformed
/// content-decoder handoff). A panic leaves the session unclean so the next
/// launch reports it.
pub struct CleanSessionGuard {
    armed: bool,
}

impl CleanSessionGuard {
    pub fn arm() -> Self {
        Self { armed: true }
    }

    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CleanSessionGuard {
    fn drop(&mut self) {
        if should_mark_session_clean(self.armed, std::thread::panicking()) {
            crate::util::crash::mark_run_clean();
        }
    }
}

/// Install the launcher's content-decoder handoff from standard input before
/// any map or mod is read. Kept separate so a failure path is testable without
/// touching the process stdin.
pub fn install_content_decoder_from_stdin() -> Result<()> {
    let handoff = crate::util::content_crypt::Handoff::read_from_stdin(
        crate::util::content_crypt::STDIN_READ_TIMEOUT,
    )
    .map_err(|error| anyhow::anyhow!("cannot read the content decoder on standard input: {error}"));
    finish_decoder_handoff(handoff, crate::app::content_decoder::install_once)
}

fn finish_decoder_handoff<T>(
    handoff: Result<T>,
    install: impl FnOnce(T) -> std::result::Result<(), String>,
) -> Result<()> {
    let handoff = handoff?;
    install(handoff).map_err(anyhow::Error::msg)
}

fn run_with(
    launch_mode: AppLaunchMode,
    app_bundle: bool,
    event_loop: EventLoop<()>,
    mut mod_switch: Option<crate::app::mods::ModSwitch>,
    open_replays: Option<restart::OpenReplays>,
) -> Result<RunEnd> {
    struct StopWatchdogOnDrop;
    impl Drop for StopWatchdogOnDrop {
        fn drop(&mut self) {
            crate::util::observability::stop_watchdog();
        }
    }
    let _watchdog_stop = StopWatchdogOnDrop;
    crate::util::crash::breadcrumb("lifecycle/run_start", 0);
    // Every ordinary return (including an early validation error or the
    // already-running bailout) ends the session cleanly; a panic anywhere in
    // this function leaves it unclean so the next start reports the crash.
    let mut clean_session = CleanSessionGuard::arm();
    crate::app::startup_timing::mark("event loop ready");
    crate::util::crash::breadcrumb("lifecycle/event_loop_ready", 0);
    // Android reaches here without `main`; on the desktop `main` started it.
    #[cfg(not(target_arch = "wasm32"))]
    crate::sim::parallel::start_worker_pool();
    crate::app::startup_timing::mark("worker pool ready");
    // A player started this launch and may have no console: a failure that
    // ends it shows a message box. Spawn, capture and other replay launches
    // come from other programs and scripts, which must never wait on a click.
    // Desktop `main` already did this before opening the log; this covers
    // Android and callers that enter `run_with` directly.
    let watched = match &launch_mode {
        AppLaunchMode::Interactive(_) => true,
        AppLaunchMode::Replay(request) => request.from_list(),
        _ => false,
    };
    if watched {
        crate::app::system_dialog::enable_fatal_messages();
        // Those messages read in the system's language until the settings
        // folder's choice loads (`initialize`).
        crate::i18n::init(None, None);
    }

    // Callers supplying their own loop share the same exit output. Desktop
    // startup handles this before creating its event loop.
    if let AppLaunchMode::Exit(exit) = launch_mode {
        return Ok(RunEnd::status(print_exit(exit)));
    }

    // Native claims its single-instance gate before it creates a window: a
    // second copy raises and restores the running one and exits, so the two
    // never both write VERA.INI on quit. Capture modes are automation-only and
    // are deliberately left ungated so parallel captures still run —
    // VERA-internal exemption, native has no capture mode.
    #[cfg(windows)]
    let isolated_profile = match &launch_mode {
        AppLaunchMode::Spawn(_) => crate::util::config::isolated_spawn_dir()
            .map(|dir| {
                crate::util::single_instance::lock_isolated_spawn(dir, &std::env::current_dir()?)
            })
            .transpose()?,
        _ => None,
    };
    let _instance_guard = match &launch_mode {
        #[cfg(windows)]
        AppLaunchMode::Spawn(_) if isolated_profile.is_some() => None,
        AppLaunchMode::Interactive(_) | AppLaunchMode::Spawn(_) | AppLaunchMode::Replay(_) => {
            match crate::util::single_instance::acquire(crate::app::WINDOW_TITLE) {
                crate::util::single_instance::SingleInstance::Acquired(guard) => Some(guard),
                crate::util::single_instance::SingleInstance::AlreadyRunning => {
                    if matches!(
                        &launch_mode,
                        AppLaunchMode::Spawn(_) | AppLaunchMode::Replay(_)
                    ) {
                        anyhow::bail!(
                            "cannot start an external session or replay while another VERA20k instance is running"
                        );
                    }
                    // Recorded gap: native also exits with a success status
                    // here, so a live-smoke harness that only checks the exit
                    // code reads "already running" as a clean run. Anything
                    // asserting on a window must assert on the window.
                    log::info!("VERA20k is already running — raised the existing window");
                    return Ok(RunEnd::status(0));
                }
            }
        }
        _ => None,
    };
    crate::app::startup_timing::mark("single instance ready");

    // Create the app and hand control to the event loop.
    // This blocks until the window is closed.
    let mut app: crate::app::App = match launch_mode {
        AppLaunchMode::Exit(_) => {
            unreachable!("a startup exit returned above")
        }
        AppLaunchMode::Interactive(options) => {
            // Pass the parsed process policy to its consumers: options,
            // audio and retained asset ownership.
            log::info!("Retail startup switches: {options:?}");
            let mut app = crate::app::App::new(options);
            if app_bundle {
                app.ask_for_game_folder_first();
            }
            app
        }
        AppLaunchMode::Spawn(options) => crate::app::App::new_spawn(options)?,
        AppLaunchMode::Replay(request) => crate::app::App::new_replay(request),
        #[cfg(feature = "video")]
        AppLaunchMode::ReplayVideo(request) => crate::app::App::new_replay_video(request),
        // A hidden map-picture run is desktop automation the menus start; it
        // watches its parent's lifetime and never reaches Android.
        AppLaunchMode::MapPicture(mut request) => {
            mod_switch = request.take_mod_switch(mod_switch.take())?;
            crate::app::map_picture::watch_lifetime();
            crate::app::App::new_map_picture(request)
        }
        AppLaunchMode::ShellCapture(request) => {
            request.validate_runtime_environment()?;
            crate::app::App::new_shell_capture(request)
        }
        AppLaunchMode::TacticalCapture(request) => {
            request.validate_runtime_environment()?;
            crate::app::App::new_tactical_capture(request)
        }
    };
    app.set_launch_choices(mod_switch, open_replays);
    app.set_sim_wake(event_loop.create_proxy());
    crate::app::startup_timing::mark("app ready");
    crate::util::crash::breadcrumb("lifecycle/app_ready", 0);
    // A panic skips `exiting`, where the match replay is saved. winit stops
    // its loop and hands the panic back here (macOS and Windows catch it in
    // their callbacks; elsewhere it unwinds straight out), with `app` intact.
    // Save the replay, then let the panic end the process as before.
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        event_loop.run_app(&mut app)
    }));
    match ran {
        Ok(result) => result?,
        Err(panic) => {
            clean_session.disarm();
            crate::util::observability::stop_watchdog();
            // The game may have gone on for a moment after a worker's panic.
            crate::util::match_exit::leaving(crate::util::match_exit::Ended::Crashed);
            app.save_replay_after_panic();
            log::logger().flush();
            // resume_unwind skips the hook: a worker's panic gets its box here.
            crate::app::system_dialog::report_reraised_panic(&*panic);
            std::panic::resume_unwind(panic);
        }
    }
    // Written for failed launches too, before the failure returns below.
    let spawn_status = app.finish_spawn_launch();
    let restart = app.finish_run()?;
    crate::util::observability::stop_watchdog();
    crate::util::crash::breadcrumb("lifecycle/shutdown", 0);

    log::info!("VERA20k shut down cleanly");
    Ok(RunEnd {
        status: spawn_status.unwrap_or(0),
        restart,
    })
}

/// Flush the log, report a failed launch, and return the process status.
/// A successful shutdown starts the next copy when the Mods page or the
/// edition switch asked.
///
/// Any returned result — including an error from argument validation before
/// the event loop starts — is a clean session end; a panic unwinds past
/// `finish` instead of reaching this call.
pub fn finish(result: Result<RunEnd>) -> Result<i32> {
    crate::util::observability::stop_watchdog();
    crate::util::crash::mark_run_clean();
    if let Err(error) = &result {
        log::error!("VERA20k exited with an error: {error:#}");
    }
    log::logger().flush();
    let RunEnd { status, restart } = result?;
    if status == 0
        && let Some(restart) = restart
    {
        restart::start_again(restart);
    }
    // docs/en/spawn.md: a `-SPAWN` launch exits with its result's status.
    Ok(status)
}

#[cfg(all(test, tests_root))]
mod tests {
    use super::{
        finish_decoder_handoff, is_interactive_invocation, restart, run_with_args,
        should_mark_session_clean,
    };
    use std::ffi::OsString;
    use std::sync::{Arc, Mutex};

    #[test]
    fn only_an_interactive_launch_shows_player_dialogs() {
        assert!(is_interactive_invocation(&[]));
        assert!(!is_interactive_invocation(&[OsString::from("-SPAWN")]));
        assert!(!is_interactive_invocation(&[OsString::from("--replay")]));
        let from_list = ["--replay", "a.yrrp", "--ra2-dir", "b"].map(OsString::from);
        assert!(!is_interactive_invocation(&from_list));
        let from_list: Vec<_> = from_list
            .into_iter()
            .chain([restart::FROM_REPLAY_LIST.into()])
            .collect();
        assert!(is_interactive_invocation(&from_list));
        assert!(!is_interactive_invocation(&[OsString::from(
            "--shell-capture"
        )]));
        assert!(!is_interactive_invocation(&[OsString::from(
            "--map-picture"
        )]));
    }

    /// The copy that was to play a recording leads back to the page that
    /// started it, once, with the reason.
    #[test]
    fn a_recording_that_does_not_open_leads_back_to_the_list() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.yrrp");
        std::fs::write(&file, b"text").unwrap();
        let mut args: Vec<OsString> = vec![
            "--replay".into(),
            file.into(),
            "--ra2-dir".into(),
            folder.path().into(),
        ];
        assert!(run_with_args(false, args.clone()).is_err());
        args.push(restart::FROM_REPLAY_LIST.into());
        let end = run_with_args(false, args).unwrap();
        assert_eq!(end.status, 0);
        let Some(restart::Restart::ReplayList { problem }) = end.restart else {
            panic!("back to the list")
        };
        assert!(!problem.unwrap().is_empty());
    }

    #[test]
    fn an_unwinding_run_does_not_mark_its_session_clean() {
        let observed = Arc::new(Mutex::new(None));
        struct Probe(Arc<Mutex<Option<bool>>>);
        impl Drop for Probe {
            fn drop(&mut self) {
                *self.0.lock().unwrap() =
                    Some(should_mark_session_clean(true, std::thread::panicking()));
            }
        }
        let probe = Probe(Arc::clone(&observed));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _probe = probe;
            panic!("unwind through the session guard");
        }));
        assert!(result.is_err());
        assert_eq!(*observed.lock().unwrap(), Some(false));
    }

    #[test]
    fn content_decoder_handoff_failure_is_an_ordinary_error() {
        let result = finish_decoder_handoff(Ok(()), |_| Err("decoder rejected".to_owned()));
        let error = result.expect_err("decoder install failure must surface");
        assert!(error.to_string().contains("decoder rejected"), "{error:#}");
    }

    #[test]
    fn native_help_exits_without_initializing_an_event_loop() {
        // The test runs off the main thread, where constructing an OS event
        // loop would fail even on a machine with a display server.
        // WinMain returns 1 on this path (0x006BE161).
        assert_eq!(
            run_with_args(false, [OsString::from("-h")]).unwrap().status,
            1
        );
        // An invalid `-X` tail leaves the same way (0x0052FB41).
        assert_eq!(
            run_with_args(false, [OsString::from("-XA")])
                .unwrap()
                .status,
            1
        );
    }
}
