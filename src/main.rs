// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k — entry point.
//!
//! Runs the CLI-only switches (replay verification, retail data check, language
//! file check, the version, the headless spawn probe and random-map file), then delegates
//! start-up to [`vera20k::entry`], which owns the logging, panic reporting and
//! event-loop work. Android has no `main`; its cdylib (the `vera20k-android` crate in
//! `android/`) reaches the same start-up through `entry::run_with_loop`.
//!
//! Module declarations live in lib.rs so integration tests can import them.

// Release games are GUI applications. Keep the console for development builds;
// the file logger below retains diagnostics when Windows supplies no console.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use anyhow::Result;
use std::process::ExitCode;

// On Windows the game allocates through mimalloc instead of the process heap
// (Cargo.toml, "Windows memory allocator"). Only this program: the tools and
// the tests keep the system allocator.
#[cfg(windows)]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> Result<ExitCode> {
    // Return through the platform runtime so Windows runs the C runtime's
    // shutdown hooks, including LLVM's profile writer.
    let status = u8::try_from(run()?)?;
    Ok(ExitCode::from(status))
}

fn run() -> Result<i32> {
    // The launcher's sign-in ticket leaves the environment before
    // anything else runs, so no process this game starts inherits it.
    // SAFETY: nothing has started a thread yet; the worker pool starts below.
    unsafe { vera20k::util::launch_ticket::take_from_env() };
    // The Windows crash helper is the game executable in a hidden mode. It
    // must never initialize logging or touch the main session; after writing
    // a crash dump from an interactive launch it may show the crash dialog.
    #[cfg(target_os = "windows")]
    let crash_helper = vera20k::util::crash::run_crash_helper_from_args(
        vera20k::app::system_dialog::report_native_crash,
        vera20k::app::system_dialog::report_native_hang,
    );
    #[cfg(not(target_os = "windows"))]
    let crash_helper = vera20k::util::crash::run_crash_helper_from_args(|_| {}, |_| {});
    if let Some(code) = crash_helper {
        return Ok(code);
    }
    // Training starts its own simulation pool. The final installer build
    // has neither this switch nor the benchmark code.
    #[cfg(vera20k_pgo_train)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--pgo-train")
    {
        vera20k_core::run_pgo_training(std::env::args().skip(2)).map_err(anyhow::Error::msg)?;
        return Ok(0);
    }
    let mut args = Vec::new();
    let mut decoder_on_stdin = false;
    let mut diagnostic_requested = false;
    let mut input = std::env::args_os().skip(1);
    while let Some(arg) = input.next() {
        if arg == vera20k::util::content_crypt::STDIN_FLAG {
            decoder_on_stdin = true;
        } else if arg == "--settings-dir" {
            let folder = input
                .next()
                .ok_or_else(|| anyhow::anyhow!("--settings-dir needs a folder"))?;
            vera20k::util::config::set_settings_dir(folder.into())?;
        } else if arg == "--diagnostic" {
            diagnostic_requested = true;
        } else {
            args.push(arg);
        }
    }
    let cli_only = is_cli_only_invocation(&args);
    let mut app_bundle = false;
    // Dropped at the end of `run`, after every early return and `entry::finish`.
    let mut _clean_session: Option<vera20k::entry::CleanSessionGuard> = None;
    // A normal launch opens its crash session, panic hook, native handlers and
    // watchdog before the worker pool, replay checks, config or app startup,
    // so a crash during early startup still gets a report and dialog.
    if !cli_only {
        vera20k::util::diagnostics::configure_from_env_or_cli(diagnostic_requested);
        app_bundle = vera20k::app::app_bundle::enter_data_folder();
        let log_path = vera20k::entry::init_logging_with_args(&args);
        // Cover every early return after logging opened (including decoder
        // handoff errors) with the same clean-session guard used by the app
        // event loop. `finish` marks the session clean again at normal exit.
        _clean_session = Some(vera20k::entry::CleanSessionGuard::arm());
        if vera20k::entry::startup_refused() {
            // Another main game copy owns logs/ra2.lock; the existing window was
            // raised on Windows and stderr says why where a console exists.
            return Ok(1);
        }
        vera20k::entry::log_banner(log_path.as_deref());
    }
    // The launcher's content decoder, before anything reads a mod or a map:
    // the probes below read them too.
    if decoder_on_stdin {
        vera20k::entry::install_content_decoder_from_stdin()?;
    }
    // The Windows installer delegates byte-preserving profile updates to the
    // same code the desktop folder picker uses, before the game opens a window.
    if args.first().is_some_and(|arg| arg == "--set-game-dir") {
        anyhow::ensure!(
            args.len() == 2 && !args[1].is_empty(),
            "--set-game-dir needs one folder"
        );
        let directory = vera20k::util::config::requested_settings_dir()
            .ok_or_else(|| anyhow::anyhow!("--set-game-dir requires --settings-dir"))?;
        vera20k::util::config::select_game_folder(directory, &std::path::absolute(&args[1])?)?;
        return Ok(0);
    }
    if cli_only {
        vera20k::util::diagnostics::configure_from_env_or_cli(diagnostic_requested);
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    if args.iter().any(|arg| arg == "--crash-summary") {
        return Ok(vera20k::util::crash::analysis::try_cli(&args).unwrap_or(2));
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    if args.iter().any(|arg| arg == "--crash-history") {
        let _app_bundle = vera20k::app::app_bundle::enter_data_folder();
        return Ok(vera20k::util::crash::history::try_cli(&args).unwrap_or(2));
    }
    // `--export-diagnostics` reads what the game already wrote under logs/.
    // Run it before the worker pool, logger and banner so stdout is one JSON line.
    if args.iter().any(|arg| arg == "--export-diagnostics") {
        let _app_bundle = vera20k::app::app_bundle::enter_data_folder();
        return Ok(vera20k::util::diagnostics::try_export_cli(&args).unwrap_or(2));
    }
    // Before any switch below simulates: the pool's workers take simulation
    // items and need the game's stack (`sim::parallel::worker_pool`).
    #[cfg(not(target_arch = "wasm32"))]
    vera20k::sim::parallel::start_worker_pool();
    // `-ra2` selects the original Red Alert 2 non-md INI roots. Record it
    // before any CLI switch below can load config, so every GameConfig::load
    // resolves the same roots. The saved edition is read with VERA.INI
    // (`GameConfig::use_ra2_mode`).
    {
        let refs: Vec<_> = args.iter().map(std::ffi::OsString::as_os_str).collect();
        vera20k::util::ra2_launch::configure(&refs);
    }
    if let Some(result) = vera20k::app::frontend::launch::try_replay_verify(args.iter().cloned()) {
        return result;
    }
    if let Some(result) = vera20k::app::frontend::launch::try_game_data_check(args.iter().cloned())
    {
        return result;
    }
    if let Some(result) = vera20k::app::frontend::launch::try_language_check(args.iter().cloned()) {
        return result;
    }
    // docs/en/spawn.md "Version": this build's version; JSON on stdout.
    if let Some(result) = vera20k::app::frontend::launch::try_version(args.iter().cloned()) {
        return result;
    }
    // docs/en/spawn.md: headless launch compatibility probe; JSON on stdout.
    if let Some(result) = vera20k::app::frontend::launch::try_probe(args.iter().cloned()) {
        return result;
    }
    // docs/en/spawn.md "Random maps": headless random-map file; JSON on stdout.
    if let Some(result) = vera20k::app::frontend::launch::try_generate_map(args.iter().cloned()) {
        return result;
    }
    vera20k::entry::finish(vera20k::entry::run_with_args(app_bundle, args))
}

/// Commands that print one result and exit without a game window (and
/// currently without a log file) must not rotate `ra2.log` or open a crash
/// session. Everything else is a game or capture launch covered by early
/// crash capture.
fn is_cli_only_invocation(args: &[std::ffi::OsString]) -> bool {
    let first = args.first().and_then(|arg| arg.to_str());
    matches!(
        first,
        Some(
            "--replay-verify"
                | "--check-game-data"
                | "--check-language"
                | "--version"
                | "--probe"
                | "--generate-map"
                | "--set-game-dir"
                | "--pgo-train"
        )
    ) || args.iter().any(|arg| {
        matches!(
            arg.to_str(),
            Some("--crash-summary" | "--crash-history" | "--export-diagnostics")
        )
    })
}
