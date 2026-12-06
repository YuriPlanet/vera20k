//! Horizon entry point for the shared client, with no probe timeout.

use anyhow::{Context, Result};

#[cfg(not(feature = "horizon-frame-profile"))]
const DIRECTORY: &str = "sdmc:/switch/vera20k";
#[cfg(feature = "horizon-frame-profile")]
const DIRECTORY: &str = "sdmc:/switch/vera20k-profile";

#[cfg(feature = "horizon-frame-profile")]
#[unsafe(no_mangle)]
unsafe extern "C" fn platform_perf_log(message: *const std::ffi::c_char) {
    let message = unsafe { std::ffi::CStr::from_ptr(message) };
    log::info!(target: "switch::perf", "{}", message.to_string_lossy());
}

// C diagnostics use the same persistent logger as the client.
#[unsafe(no_mangle)]
unsafe extern "C" fn platform_fps_log(message: *const std::ffi::c_char) {
    let message = unsafe { std::ffi::CStr::from_ptr(message) };
    log::info!(target: "switch::fps", "{}", message.to_string_lossy());
    // These lines are deduplicated and rare, and they are what a crashed run is
    // diagnosed from. Publish them instead of leaving them in the log buffer.
    log::logger().flush();
}

unsafe extern "C" {
    fn platform_fps_start();
    fn platform_console_init();
    fn platform_applet_type() -> i32;
    fn platform_mount_user_save() -> u32;
    fn platform_commit_user_save() -> u32;
    fn platform_unmount_user_save();
    fn platform_commit_sdmc() -> u32;
    fn platform_console_line(text: *const std::ffi::c_char);
    fn ver20k_applet_guide() -> i32;
}

fn run() -> Result<()> {
    unsafe { platform_console_init() };
    let applet_type = unsafe { platform_applet_type() };
    if applet_type != 0 && applet_type != 4 {
        // Album / homebrew-menu launches are LibraryApplets. The full client
        // (GPU + retail atlas) cannot run there, so never start the game:
        // show the bundled guide and offer to install the desktop forwarder.
        let choice = unsafe { ver20k_applet_guide() };
        return match choice {
            0 => Ok(()),  // user chose to exit
            1 => Ok(()),  // forwarder installed, relaunching as Application
            -2 => Err(anyhow::anyhow!("applet launch: installed desktop-icon version could not be verified")),
            -3 => Err(anyhow::anyhow!("applet launch: HOME still reports older desktop-icon control data")),
            _ => Err(anyhow::anyhow!("applet launch: desktop-icon install failed")),
        };
    }
    let save_result = unsafe { platform_mount_user_save() };
    anyhow::ensure!(
        save_result == 0,
        "mount user save data failed: {save_result:#010x}; launch the installed NSP and select a user"
    );
    let result = run_mounted();
    // The file logger buffers. Publish its tail before the save unmount and the
    // SD commit, so an error return that skips winit's exiting hook still leaves
    // the run's log on the card.
    log::logger().flush();
    // App::run has returned and dropped its file handles before the final commit.
    if let Err(error) = commit_user_save() {
        // A save commit failure must never turn a clean exit into an error.
        log::warn!("Committing user save data on exit failed: {error:#}");
    }
    unsafe { platform_unmount_user_save() };
    result
}

fn run_mounted() -> Result<()> {
    std::fs::create_dir_all(DIRECTORY).context("create client data directory")?;
    std::env::set_current_dir(DIRECTORY).context("enter client data directory")?;
    import_legacy_saves()?;
    // The save-data device caps one write at its 16 MiB journal, so saves move
    // to the SD card once per account. The console still owns the screen here,
    // which is the only place to show the progress before the GPU starts.
    vera20k::i18n::init(None, None);
    vera20k::app::startup_save_migration(|text| {
        if let Ok(line) = std::ffi::CString::new(text) {
            unsafe { platform_console_line(line.as_ptr()) };
        }
    });
    vera20k::util::logging::sync_file_logging_from_ini(
        std::path::Path::new(DIRECTORY),
        cfg!(feature = "horizon-frame-profile"),
    );
    let log_path =
        vera20k::util::logging::init_file_logger("client").context("initialize client log")?;
    vera20k::util::logging::install_panic_hook(Some(&log_path), None);
    // GPU, applet and audio initialization consume kernel sessions. Connect to
    // the optional SaltyNX reporter before them so its port gets a free slot.
    unsafe { platform_fps_start() };
    #[cfg(feature = "horizon-frame-profile")]
    log::info!(
        target: "switch::perf",
        "Hardware profiling build={} target=horizon profile=release; \
         emulator timings are functional validation only",
        option_env!("VERA_SWITCH_BUILD").unwrap_or("unspecified")
    );
    install_worker_pool();
    log::info!("Starting shared VERA20k client on Horizon");
    vera20k::app::App::default().run()
}

/// Size rayon's global pool from the process core mask.
///
/// Rayon asks `available_parallelism`, which Horizon answers with
/// `Unsupported`, so every `sim::parallel` map — path batching, the entity
/// scans — would otherwise run on a single thread despite three usable cores.
fn install_worker_pool() {
    let workers = vera20k::util::parallel::worker_count();
    let builder = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .thread_name(|index| format!("rayon-{index}"))
        .start_handler(|index| {
            #[cfg(feature = "horizon-frame-profile")]
            {
                unsafe extern "C" {
                    fn platform_perf_thread_name(name: *const std::ffi::c_char);
                }
                let name = std::ffi::CString::new(format!("rayon-{index}")).unwrap();
                unsafe { platform_perf_thread_name(name.as_ptr()) };
            }
            #[cfg(not(feature = "horizon-frame-profile"))]
            let _ = index;
        });
    match vera20k::util::parallel::install_horizon_worker_pool(builder) {
        Ok(()) => log::info!("Global worker pool: {workers} thread(s)"),
        Err(err) => log::warn!("Global worker pool unavailable: {err}"),
    }
}

fn commit_user_save() -> Result<()> {
    let result = unsafe { platform_commit_user_save() };
    anyhow::ensure!(result == 0, "commit user save data failed: {result:#010x}");
    Ok(())
}

fn import_legacy_saves() -> Result<()> {
    let legacy = std::path::Path::new(DIRECTORY).join("saves");
    let savedata = std::path::Path::new("vera20k-user:/saves");
    let marker = savedata.join(".legacy-import-complete");
    // A fresh Switch user has no save data yet: never let the legacy import
    // abort startup. Every failure below is logged and skipped.
    if marker.try_exists().unwrap_or(false) {
        return Ok(());
    }
    if !legacy.is_dir() {
        return Ok(());
    }
    if let Err(error) = std::fs::create_dir_all(savedata) {
        log::warn!("legacy save import: cannot create user save directory: {error}");
        return Ok(());
    }
    let mut imported = false;
    let entries = match std::fs::read_dir(&legacy) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("legacy save import: cannot read {legacy:?}: {error}");
            return Ok(());
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                log::warn!("legacy save import: bad directory entry: {error}");
                continue;
            }
        };
        if !entry.file_type().map(|kind| kind.is_file()).unwrap_or(false) {
            continue;
        }
        if !matches!(
            entry.path().extension().and_then(|extension| extension.to_str()),
            Some("bin" | "sav")
        ) {
            continue;
        }
        let destination = savedata.join(entry.file_name());
        match std::fs::symlink_metadata(&destination) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("legacy save import: inspect {}: {error}", destination.display());
                continue;
            }
        }
        // A partial copy must never look like a published save on the next run.
        let stage = savedata.join(".legacy-import-stage");
        let _ = std::fs::remove_file(&stage);
        let result = (|| -> std::io::Result<()> {
            let mut source = std::fs::File::open(entry.path())?;
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&stage)?;
            std::io::copy(&mut source, &mut output)?;
            // Durability goes through fsdevCommitDevice (commit_user_save), not
            // a per-file fsync: libnx fsdev has no working fsync and reports EIO,
            // which is what made the old import fail for a brand-new user.
            drop(output);
            std::fs::rename(&stage, &destination)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                if let Err(error) = commit_user_save() {
                    log::warn!("legacy save import: commit failed: {error:#}");
                }
                imported = true;
            }
            Err(error) => {
                let _ = std::fs::remove_file(&stage);
                log::warn!(
                    "legacy save import: skipped {}: {error}",
                    entry.file_name().to_string_lossy()
                );
            }
        }
    }
    // Record completion per account. A marker failure stays non-fatal: the next
    // launch just re-checks the already-copied files.
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)
    {
        Ok(marker_file) => {
            drop(marker_file);
            let _ = commit_user_save();
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => log::warn!("legacy save import: cannot write marker: {error}"),
    }
    if imported {
        log::info!("Imported legacy SD saves into the selected user's save data");
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> i32 {
    let status = match run() {
        Ok(()) => 0,
        Err(error) => {
            log::error!("Client exited with an error: {error:#}");
            let _ = std::fs::write(
                format!("{DIRECTORY}/client.last-error.txt"),
                format!("{error:#}\n"),
            );
            1
        }
    };
    log::info!("Horizon client shutdown: status={status}");
    log::logger().flush();
    unsafe { platform_commit_sdmc() };
    status
}
