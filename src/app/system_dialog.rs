//! The system's own dialogs, for what the game window cannot show: a startup
//! that never got a working window or renderer, a panic, a graphics device
//! lost at startup or while playing, and a start on the system's software renderer, whose
//! window stays blank for minutes. A Windows
//! release build has no console and the app bundle and AppImage none either,
//! so without these the game would vanish with only the log knowing why. The
//! first-launch game folder questions (`app_bundle`) use the same macOS alert
//! and Linux dialog tool.
//!
//! Windows shows `MessageBoxW`, macOS an `NSAlert` and Linux `zenity` or
//! `kdialog`, whichever is installed; without either, stderr is all there is.
//!
//! Their words come from VERA's language files (`crate::i18n`), in the
//! language `app::initialize` chose; a failure before that reads in English.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

#[cfg(target_os = "windows")]
mod native_crash;

/// Whether a fatal failure may wait on a click; see [`enable_fatal_messages`].
static FATAL_MESSAGES: AtomicBool = AtomicBool::new(false);
/// Set by the first fatal message, so a panic that brings down a second thread
/// does not stack another box over it.
static FATAL_MESSAGE_SHOWN: AtomicBool = AtomicBool::new(false);
/// The thread that turned fatal messages on: the game's main thread, whose
/// panic always ends the game. A worker's panic may not (the random map
/// dialog recovers from its generator's death), so it gets no box unless the
/// main thread re-raises it ([`report_reraised_panic`]).
static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();

/// Record the launcher thread before the panic hook is installed, so a panic
/// during early startup is recognized as fatal instead of a recoverable worker
/// panic. Call it from the main thread.
pub fn mark_main_thread() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
}

/// Let fatal failures, and the software renderer's warning, show a message
/// box. Only a launch a player is watching turns this on; captures, `-SPAWN`
/// test runs and tests leave it off so that nothing unattended waits on a
/// click.
/// Call it from the main thread.
pub fn enable_fatal_messages() {
    mark_main_thread();
    FATAL_MESSAGES.store(true, Ordering::Release);
}

/// What the last worker thread's panic said, kept for the box the main
/// thread shows if that panic is re-raised there.
///
/// This and the flags above are process-wide statics because the panic hook
/// ([`report_panic`]) has no receiver and runs on whichever thread panicked;
/// the lock and atomics are for that thread boundary.
static WORKER_PANIC: Mutex<Option<String>> = Mutex::new(None);

/// The panic hook's notifier (`util::logging::install_panic_hook`). It runs
/// after the log and `except.txt` are written, and must not panic itself.
pub fn report_panic(info: &std::panic::PanicHookInfo<'_>) {
    let on_main = MAIN_THREAD.get() == Some(&std::thread::current().id());
    if on_main {
        // The game ends here; the network must not answer for it while the
        // box waits. A worker's panic may not end it, so it stops nothing.
        crate::net::udp::stop_io_after_crash();
    }
    if let Some(what) = note_panic(on_main, info.to_string(), &WORKER_PANIC)
        && show_crash(what)
    {
        crate::util::crash::note_panic_notified();
    }
}

/// The main thread is about to re-raise a panic it caught
/// (`entry::run_app`). `resume_unwind` does not run the panic hook, so a
/// panic that began on a worker (pooled sim work, the frame hand-off thread)
/// would end the game with no box; show it here. A panic that began on the
/// main thread already showed its box, and [`show_fatal`] shows only one.
pub fn report_reraised_panic(payload: &(dyn Any + Send)) {
    crate::net::udp::stop_io_after_crash();
    if show_crash(reraised_panic_text(payload, &WORKER_PANIC)) {
        crate::util::crash::note_panic_notified();
    }
}

/// A panic the hook saw: the text for a box now, on the main thread, or
/// `None` on a worker, whose text is kept in case the main thread re-raises
/// it. A worker's panic alone shows nothing: it may not end the game.
fn note_panic(on_main: bool, what: String, worker: &Mutex<Option<String>>) -> Option<String> {
    if on_main {
        return Some(what);
    }
    *worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(what);
    None
}

/// The text for a re-raised panic: the worker's own report (it has the
/// source location) when it is this panic's, else the payload's message.
fn reraised_panic_text(payload: &(dyn Any + Send), worker: &Mutex<Option<String>>) -> String {
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("");
    worker
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .filter(|what| !message.is_empty() && what.contains(message))
        .unwrap_or_else(|| message.to_owned())
}

fn show_crash(what: String) -> bool {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let (lost_device, retry) = {
        let lost = crate::render::gpu::lost_device();
        let retry = lost.and_then(|_| crate::app::persistence::startup_backend::record_loss());
        if lost.is_none() {
            // A panic on a working device is not the graphics API's fault.
            crate::app::persistence::startup_backend::forget_start();
        }
        (lost, retry)
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let (lost_device, retry) = (None, None);
    let (title, text) = crash_message(what, lost_device, retry);
    show_fatal(&title, &text)
}

/// The box for a panic. After the graphics device was lost (`lost_device`
/// is what the driver said), a panic is the loss's consequence: wgpu panics
/// on the first buffer it maps on the dead device, which at startup comes
/// before the frame loop could close the game (`App::close_after_graphics_loss`).
/// The player then reads about the driver, not about an internal error, and
/// which API the next start draws through when the loss came before startup
/// finished (`retry`); the log keeps the panic.
fn crash_message(
    mut what: String,
    lost_device: Option<&str>,
    retry: Option<wgpu::Backend>,
) -> (String, String) {
    if let Some(error) = lost_device {
        return graphics_lost_message(&GraphicsLost {
            error: error.to_owned(),
            saved: None,
            retry,
        });
    }
    if let Some((end, _)) = what.char_indices().nth(600) {
        what.truncate(end);
        what.push('…');
    }
    (
        crate::i18n::tr("VERA:CrashTitle"),
        crate::i18n::tr_fill("VERA:CrashText", &[("panic", &what), ("log", &log_note())]),
    )
}

/// Show the crash box from the pre-started Windows crash helper after it
/// wrote the minidump. The helper is a separate process started at launch, so
/// the crashing game's exception handler never creates a window or waits for a
/// click. Only an interactive launch asks the helper to call this.
#[cfg(target_os = "windows")]
pub fn report_native_crash(info: &crate::util::crash::CrashDialogInfo) {
    crate::i18n::init(None, None);
    if crate::util::observability::with_user_modal(|| native_crash::show(info)) {
        return;
    }
    let (title, message) = native_crash_message(info);
    if ask_export(
        &title,
        &message,
        &crate::i18n::tr("VERA:DiagnosticsExportPrompt"),
        &crate::i18n::tr("VERA:DiagnosticsExportAction"),
        &crate::i18n::tr("VERA:DiagnosticsExportClose"),
    ) {
        let (title, message) =
            export_result_message(crate::util::diagnostics::export_runtime_diagnostics());
        show_error(&title, &message);
    }
}

#[cfg(target_os = "windows")]
pub fn report_native_hang(info: &crate::util::crash::HangDialogInfo) {
    let thread_info = info.clone();
    let spawned = std::thread::Builder::new()
        .name("hang-dialog".to_owned())
        .spawn(move || {
            crate::i18n::init(None, None);
            let _ = native_crash::show_hang(&thread_info);
        });
    if spawned.is_err() {
        // The helper process cannot recover from a failed thread spawn; show
        // the window inline rather than dropping the only player-visible
        // notice, even though it delays the next dump request.
        crate::i18n::init(None, None);
        let _ = native_crash::show_hang(info);
    }
}

fn native_crash_message(info: &crate::util::crash::CrashDialogInfo) -> (String, String) {
    let details = format!(
        "code=0x{:08X} addr=0x{:X} tid={}",
        info.exception_code, info.exception_address, info.thread_id
    );
    let crash_dir = crate::i18n::tr_fill(
        "VERA:DiagnosticsDirectory",
        &[("path", &info.crash_dir.display().to_string())],
    );
    (
        crate::i18n::tr("VERA:CrashTitle"),
        crate::i18n::tr_fill(
            "VERA:CrashText",
            &[("panic", &details), ("log", &crash_dir)],
        ),
    )
}

/// Everything a native dialog window draws in its initial state, shared by
/// the crash, hang and fatal layouts. It is read before the window exists so
/// the window procedure never touches the language table.
#[cfg(target_os = "windows")]
struct NativeDialogText {
    info_dir: std::path::PathBuf,
    heading: String,
    subtitle: String,
    info_dir_label: String,
    info_dir_parent: String,
    info_dir_leaf: String,
    copy: String,
    copied: String,
    open_info_dir: String,
    privacy: String,
    export_action: String,
    close: String,
    content: NativeDialogContent,
}

#[cfg(target_os = "windows")]
impl NativeDialogText {
    fn has_info_dir(&self) -> bool {
        !self.info_dir.as_os_str().is_empty()
    }

    fn is_fatal(&self) -> bool {
        self.content.is_fatal()
    }
}

#[cfg(target_os = "windows")]
enum NativeDialogContent {
    Crash {
        error_type_label: String,
        address_label: String,
        thread_label: String,
        dump_label: String,
        error_type: String,
        address: String,
        thread_id: String,
        dump_name: String,
        dump_size: Option<String>,
    },
    Fatal {
        body: String,
    },
}

#[cfg(target_os = "windows")]
impl NativeDialogContent {
    fn is_fatal(&self) -> bool {
        matches!(self, Self::Fatal { .. })
    }
}

#[cfg(target_os = "windows")]
fn native_crash_text(info: &crate::util::crash::CrashDialogInfo) -> NativeDialogText {
    let (dump_name, dump_size) = native_dump_display(info);
    let (info_dir_parent, info_dir_leaf) = split_path_lines(&info.crash_dir);
    NativeDialogText {
        info_dir: info.crash_dir.clone(),
        heading: crate::i18n::tr("VERA:CrashDialogHeading"),
        subtitle: crate::i18n::tr("VERA:CrashDialogSubtitle"),
        info_dir_label: crate::i18n::tr("VERA:CrashDialogCrashDir"),
        info_dir_parent,
        info_dir_leaf,
        copy: crate::i18n::tr("VERA:CrashDialogCopy"),
        copied: crate::i18n::tr("VERA:CrashDialogCopied"),
        open_info_dir: crate::i18n::tr("VERA:CrashDialogOpenCrashDir"),
        privacy: crate::i18n::tr("VERA:CrashDialogPrivacy"),
        export_action: crate::i18n::tr("VERA:DiagnosticsExportAction"),
        close: crate::i18n::tr("VERA:DiagnosticsExportClose"),
        content: NativeDialogContent::Crash {
            error_type_label: crate::i18n::tr("VERA:CrashDialogErrorType"),
            address_label: crate::i18n::tr("VERA:CrashDialogCrashAddress"),
            thread_label: crate::i18n::tr("VERA:CrashDialogThreadId"),
            dump_label: crate::i18n::tr("VERA:CrashDialogDumpFile"),
            error_type: native_error_type(info.exception_code),
            address: format!("0x{:X}", info.exception_address),
            thread_id: info.thread_id.to_string(),
            dump_name,
            dump_size,
        },
    }
}

#[cfg(target_os = "windows")]
fn native_hang_text(info: &crate::util::crash::HangDialogInfo) -> NativeDialogText {
    let (dump_name, dump_size) = match info.dump_status {
        1 | 2 => (
            format!("hang-{}.dmp", info.sequence),
            Some(format_byte_size(info.dump_size)),
        ),
        3 => (crate::i18n::tr("VERA:CrashDialogDumpTooLarge"), None),
        _ => (crate::i18n::tr("VERA:CrashDialogDumpMissing"), None),
    };
    let (info_dir_parent, info_dir_leaf) = split_path_lines(&info.crash_dir);
    NativeDialogText {
        info_dir: info.crash_dir.clone(),
        heading: crate::i18n::tr("VERA:HangDialogHeading"),
        subtitle: crate::i18n::tr("VERA:HangDialogSubtitle"),
        info_dir_label: crate::i18n::tr("VERA:CrashDialogCrashDir"),
        info_dir_parent,
        info_dir_leaf,
        copy: crate::i18n::tr("VERA:CrashDialogCopy"),
        copied: crate::i18n::tr("VERA:CrashDialogCopied"),
        open_info_dir: crate::i18n::tr("VERA:CrashDialogOpenCrashDir"),
        privacy: crate::i18n::tr("VERA:CrashDialogPrivacy"),
        export_action: crate::i18n::tr("VERA:DiagnosticsExportAction"),
        close: crate::i18n::tr("VERA:HangDialogWait"),
        content: NativeDialogContent::Crash {
            error_type_label: crate::i18n::tr("VERA:HangDialogKind"),
            address_label: crate::i18n::tr("VERA:HangDialogDuration"),
            thread_label: crate::i18n::tr("VERA:HangDialogSequence"),
            dump_label: crate::i18n::tr("VERA:HangDialogDumpFile"),
            error_type: native_hang_kind(&info.kind),
            address: format!("{:.1} s", info.stalled_s),
            thread_id: format!("hang-{}.txt", info.sequence),
            dump_name,
            dump_size,
        },
    }
}

#[cfg(target_os = "windows")]
fn native_fatal_text(
    title: &str,
    message: &str,
    info_dir: Option<std::path::PathBuf>,
) -> NativeDialogText {
    let info_dir = info_dir.unwrap_or_default();
    let (info_dir_parent, info_dir_leaf) = if info_dir.as_os_str().is_empty() {
        (String::new(), String::new())
    } else {
        split_path_lines(&info_dir)
    };
    let (subtitle, body) = split_fatal_message(message);
    NativeDialogText {
        info_dir,
        heading: title.to_owned(),
        subtitle,
        info_dir_label: crate::i18n::tr("VERA:CrashDialogCrashDir"),
        info_dir_parent,
        info_dir_leaf,
        copy: crate::i18n::tr("VERA:CrashDialogCopy"),
        copied: crate::i18n::tr("VERA:CrashDialogCopied"),
        open_info_dir: crate::i18n::tr("VERA:CrashDialogOpenCrashDir"),
        privacy: crate::i18n::tr("VERA:CrashDialogPrivacy"),
        export_action: crate::i18n::tr("VERA:DiagnosticsExportAction"),
        close: crate::i18n::tr("VERA:DiagnosticsExportClose"),
        content: NativeDialogContent::Fatal { body },
    }
}

/// Split a fatal message into the short first paragraph the window draws as
/// its subtitle and the details its panel wraps below it. A message without
/// a paragraph break goes in the panel so no text is lost.
#[cfg(target_os = "windows")]
fn split_fatal_message(message: &str) -> (String, String) {
    if let Some((first, rest)) = message.split_once("\n\n")
        && !rest.trim().is_empty()
    {
        return (first.replace('\n', " "), rest.to_owned());
    }
    (String::new(), message.to_owned())
}

#[cfg(target_os = "windows")]
fn native_hang_kind(kind: &str) -> String {
    let key = if kind.starts_with("gpu-handoff") {
        "VERA:HangDialogKindGpuHandoff"
    } else if kind.starts_with("gpu-acquire") {
        "VERA:HangDialogKindGpuAcquire"
    } else if kind.starts_with("sim-tick") {
        "VERA:HangDialogKindSimTick"
    } else if kind.starts_with("main-loop") {
        "VERA:HangDialogKindMainLoop"
    } else {
        "VERA:HangDialogKindOther"
    };
    crate::i18n::tr(key)
}

#[cfg(target_os = "windows")]
fn native_error_type(code: u32) -> String {
    let name = crate::i18n::tr(match code {
        0xC000_0005 => "VERA:CrashErrorAccessViolation",
        0xC000_0006 => "VERA:CrashErrorInPageError",
        0xC000_001D => "VERA:CrashErrorIllegalInstruction",
        0xC000_008C => "VERA:CrashErrorBoundsExceeded",
        0xC000_0094 => "VERA:CrashErrorDivideByZero",
        0xC000_0095 => "VERA:CrashErrorIntegerOverflow",
        0xC000_0096 => "VERA:CrashErrorPrivilegedInstruction",
        0xC000_00FD => "VERA:CrashErrorStackOverflow",
        0xC000_0409 | 0xC000_0602 => "VERA:CrashErrorFastFail",
        _ => "VERA:CrashErrorUnknown",
    });
    let code = format!("0x{code:08X}");
    crate::i18n::tr_fill(
        "VERA:CrashDialogErrorFormat",
        &[("name", &name), ("code", &code)],
    )
}

#[cfg(target_os = "windows")]
fn native_dump_display(info: &crate::util::crash::CrashDialogInfo) -> (String, Option<String>) {
    // A helper timeout lets the crashing process publish its own dump under a
    // separate name before exiting. The helper's late result (success or
    // failure) must not hide that dump from the dialog.
    let fallback = info.crash_dir.join("minidump-fallback.dmp");
    if let Some(size) = crate::util::crash::positive_plain_file_len(&fallback) {
        return (
            "minidump-fallback.dmp".to_owned(),
            Some(format_byte_size(size)),
        );
    }
    match info.dump_status {
        1 | 2 => (
            "minidump.dmp".to_owned(),
            Some(format_byte_size(info.dump_size)),
        ),
        3 => (crate::i18n::tr("VERA:CrashDialogDumpTooLarge"), None),
        _ => (crate::i18n::tr("VERA:CrashDialogDumpMissing"), None),
    }
}

#[cfg(target_os = "windows")]
fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else if (bytes as f64) < GB {
        format!("{:.2} MB", bytes as f64 / MB)
    } else {
        format!("{:.2} GB", bytes as f64 / GB)
    }
}

#[cfg(target_os = "windows")]
fn split_path_lines(path: &std::path::Path) -> (String, String) {
    let leaf = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let Some(parent) = path.parent() else {
        return (String::new(), leaf);
    };
    let mut parent = parent.display().to_string();
    if parent.is_empty() {
        return (String::new(), leaf);
    }
    if !parent.ends_with(['\\', '/']) {
        parent.push(std::path::MAIN_SEPARATOR);
    }
    (parent, leaf)
}

#[cfg(target_os = "windows")]
fn native_export_summary(report: &crate::util::diagnostics::ExportReport) -> String {
    let count = report.files.len();
    let size = format_byte_size(report.size_bytes);
    crate::i18n::tr_fill(
        "VERA:CrashDialogExportSummary",
        &[("count", &count), ("size", &size)],
    )
}

#[cfg(target_os = "windows")]
fn native_export_folder(report: &crate::util::diagnostics::ExportReport) -> std::path::PathBuf {
    if report.exported_to.is_dir() {
        return report.exported_to.clone();
    }
    match report.exported_to.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    }
}

/// Tell the player that another VERA20k is already running and its window was
/// raised. Only an interactive launch shows this; automation always ignores it.
pub fn report_already_running() {
    show_error(
        &crate::i18n::tr("VERA:AlreadyRunningTitle"),
        &crate::i18n::tr("VERA:AlreadyRunningText"),
    );
}

/// Tell the player why startup failed, before the process exits.
pub fn report_startup_failure(error: &anyhow::Error) {
    if error
        .downcast_ref::<crate::render::gpu::GraphicsUnavailable>()
        .is_some()
    {
        show_fatal(
            &crate::i18n::tr("VERA:GraphicsFailedTitle"),
            &crate::i18n::tr_fill(
                "VERA:GraphicsFailedText",
                &[
                    ("advice", &crate::i18n::tr(GRAPHICS_ADVICE)),
                    ("log", &log_note()),
                    ("error", &format!("{error:#}")),
                ],
            ),
        );
    } else {
        // Not the graphics API's failure: the next start keeps it.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        crate::app::persistence::startup_backend::forget_start();
        show_fatal(
            &crate::i18n::tr("VERA:StartFailedTitle"),
            &format!("{error:#}\n\n{}", log_note()),
        );
    }
}

/// Tell the player that the game draws with the processor, on the system's
/// software renderer `adapter` (`GpuContext::software_renderer`), and what to
/// do about it. The start goes on while the box shows.
pub fn report_software_renderer(adapter: &str) {
    if FATAL_MESSAGES.load(Ordering::Acquire) {
        let (title, message) = software_renderer_message(adapter);
        show_warning_beside(title, message);
    }
}

fn software_renderer_message(adapter: &str) -> (String, String) {
    (
        crate::i18n::tr("VERA:SoftwareRendererTitle"),
        crate::i18n::tr_fill(
            "VERA:SoftwareRendererText",
            &[
                ("adapter", &adapter),
                ("advice", &crate::i18n::tr(GRAPHICS_ADVICE)),
            ],
        ),
    )
}

/// Tell the player that the graphics API `[VERA] GraphicsAPI=` names
/// (`named`) found no adapter or could not start here, that the game draws
/// through `used` instead, and which line to remove. The start goes on while
/// the box shows.
pub fn report_graphics_api_refused(named: wgpu::Backend, used: wgpu::Backend) {
    if FATAL_MESSAGES.load(Ordering::Acquire) {
        let (title, message) = graphics_api_refused_message(named, used);
        show_warning_beside(title, message);
    }
}

fn graphics_api_refused_message(named: wgpu::Backend, used: wgpu::Backend) -> (String, String) {
    use crate::app::persistence::startup_backend::api_name;
    let named = api_name(named);
    (
        crate::i18n::tr_fill("VERA:GraphicsApiRefusedTitle", &[("api", &named)]),
        crate::i18n::tr_fill(
            "VERA:GraphicsApiRefusedText",
            &[
                ("api", &named),
                ("used", &api_name(used)),
                ("log", &log_note()),
            ],
        ),
    )
}

/// Why the game closed after its graphics device was lost
/// (`App::close_after_graphics_loss`).
pub struct GraphicsLost {
    /// What the driver said (`GpuContext::device_lost`).
    pub error: String,
    /// The description the single-player match was saved under.
    pub saved: Option<String>,
    /// The API the next start draws through instead, when the loss came
    /// before startup finished (`persistence::startup_backend::record_loss`).
    pub retry: Option<wgpu::Backend>,
}

/// Tell the player that the graphics driver stopped, what was saved and
/// where the log is. The game has left the screen by then.
pub fn report_graphics_lost(lost: &GraphicsLost) {
    let (title, message) = graphics_lost_message(lost);
    show_fatal(&title, &message);
}

fn graphics_lost_message(lost: &GraphicsLost) -> (String, String) {
    let mut text = vec![crate::i18n::tr("VERA:GraphicsLostText")];
    if let Some(name) = &lost.saved {
        text.push(crate::i18n::tr_fill(
            "VERA:GraphicsLostSaved",
            &[("name", name)],
        ));
    }
    if let Some(api) = lost.retry {
        let api = crate::app::persistence::startup_backend::api_name(api);
        text.push(crate::i18n::tr_fill(
            "VERA:GraphicsLostRetry",
            &[("api", &api)],
        ));
    }
    text.push(log_note());
    text.push(crate::i18n::tr_fill(
        "VERA:GraphicsLostDetails",
        &[("error", &lost.error)],
    ));
    (crate::i18n::tr("VERA:GraphicsLostTitle"), text.join("\n\n"))
}

/// What the graphics failure advises on this system, as its text's label.
#[cfg(target_os = "windows")]
const GRAPHICS_ADVICE: &str = "VERA:GraphicsAdviceWindows";
#[cfg(target_os = "macos")]
const GRAPHICS_ADVICE: &str = "VERA:GraphicsAdviceMac";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const GRAPHICS_ADVICE: &str = "VERA:GraphicsAdviceLinux";

fn log_note() -> String {
    let log_line = match crate::util::logging::log_file() {
        Some(path) => crate::i18n::tr_fill("VERA:LogFileDetails", &[("path", &path.display())]),
        None => crate::i18n::tr("VERA:NoLogFile"),
    };
    match crate::util::crash::crash_directory() {
        Some(dir) => format!(
            "{log_line}\n{}",
            crate::i18n::tr_fill("VERA:DiagnosticsDirectory", &[("path", &dir.display())])
        ),
        None => log_line,
    }
}

fn show_fatal(title: &str, message: &str) -> bool {
    if !FATAL_MESSAGES.load(Ordering::Acquire) || FATAL_MESSAGE_SHOWN.swap(true, Ordering::AcqRel) {
        return false;
    }
    crate::util::observability::with_user_modal(|| {
        #[cfg(target_os = "windows")]
        if native_crash::show_fatal(native_fatal_text(
            title,
            message,
            crate::util::crash::crash_directory(),
        )) {
            return;
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            show_error(title, message);
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            if ask_export(
                title,
                message,
                &crate::i18n::tr("VERA:DiagnosticsExportPrompt"),
                &crate::i18n::tr("VERA:DiagnosticsExportAction"),
                &crate::i18n::tr("VERA:DiagnosticsExportClose"),
            ) {
                let (title, message) =
                    export_result_message(crate::util::diagnostics::export_runtime_diagnostics());
                show_error(&title, &message);
            }
        }
    });
    true
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn export_result_message(
    result: Result<crate::util::diagnostics::ExportReport, String>,
) -> (String, String) {
    let title = crate::i18n::tr("VERA:DiagnosticsExportTitle");
    match result {
        Ok(report) => {
            let path = report.exported_to.display().to_string();
            (
                title,
                crate::i18n::tr_fill("VERA:DiagnosticsExportedText", &[("path", &path)]),
            )
        }
        Err(error) => (
            title,
            crate::i18n::tr_fill("VERA:DiagnosticsExportFailedText", &[("error", &error)]),
        ),
    }
}

/// Ask whether to export the current logs and crash reports before the fatal
/// box closes. The dialog itself carries the failure text so a player sees one
/// box, not a message followed by a separate prompt.
#[cfg(target_os = "windows")]
fn ask_export(
    title: &str,
    message: &str,
    prompt: &str,
    _export_label: &str,
    _close_label: &str,
) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ClipCursor, IDYES, MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
        ShowCursor,
    };

    let text = format!("{message}\n\n{prompt}");
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (message, title) = (wide(&text), wide(title));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the calls; a
    // null rectangle and a null owner are documented arguments.
    unsafe {
        ClipCursor(std::ptr::null());
        for _ in 0..64 {
            if ShowCursor(1) >= 0 {
                break;
            }
        }
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

#[cfg(target_os = "macos")]
fn ask_export(
    title: &str,
    message: &str,
    prompt: &str,
    export_label: &str,
    close_label: &str,
) -> bool {
    use objc2_app_kit::NSAlertFirstButtonReturn;

    if let Some(mtm) = objc2::MainThreadMarker::new() {
        let text = format!("{message}\n\n{prompt}");
        alert(
            mtm,
            objc2_app_kit::NSAlertStyle::Critical,
            title,
            &text,
            &[export_label, close_label],
        ) == NSAlertFirstButtonReturn
    } else {
        eprintln!("{title}\n\n{message}");
        false
    }
}

#[cfg(target_os = "linux")]
fn ask_export(
    title: &str,
    message: &str,
    prompt: &str,
    export_label: &str,
    close_label: &str,
) -> bool {
    use std::process::{Command, Stdio};

    let text = format!("{title}\n\n{message}\n\n{prompt}");
    let status = match DialogTool::installed() {
        Some(DialogTool::Zenity) => Command::new("zenity")
            .args(["--question", "--no-markup", "--title=VERA20k"])
            .arg(format!("--text={text}"))
            .arg(format!("--ok-label={export_label}"))
            .arg(format!("--cancel-label={close_label}"))
            .stdin(Stdio::null())
            .status(),
        Some(DialogTool::Kdialog) => Command::new("kdialog")
            .args([
                "--title",
                "VERA20k",
                "--yes-label",
                export_label,
                "--no-label",
                close_label,
                "--yesno",
            ])
            .arg(&text)
            .stdin(Stdio::null())
            .status(),
        None => {
            eprintln!("{text}");
            return false;
        }
    };
    matches!(status, Ok(status) if status.success())
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
)))]
fn ask_export(
    title: &str,
    message: &str,
    _prompt: &str,
    _export_label: &str,
    _close_label: &str,
) -> bool {
    eprintln!("{title}\n\n{message}");
    false
}

/// Show an error box and wait until the player closes it.
#[cfg(target_os = "windows")]
fn show_error(title: &str, message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ClipCursor, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW, ShowCursor,
    };

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (message, title) = (wide(message), wide(title));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the calls; a
    // null rectangle and a null owner are documented arguments.
    unsafe {
        // The game may hold the pointer inside its window and hidden there
        // (`input::cursor`); the box needs it free and visible.
        ClipCursor(std::ptr::null());
        for _ in 0..64 {
            if ShowCursor(1) >= 0 {
                break;
            }
        }
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// Show an error box and wait until the player closes it. AppKit runs it on
/// the main thread only; elsewhere the log and stderr have to do.
#[cfg(target_os = "macos")]
fn show_error(title: &str, message: &str) {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        alert(
            mtm,
            objc2_app_kit::NSAlertStyle::Critical,
            title,
            message,
            &[],
        );
    }
}

/// Run an alert modally and return the button the player chose; no
/// `buttons` gives AppKit's own OK.
#[cfg(target_os = "macos")]
pub fn alert(
    mtm: objc2::MainThreadMarker,
    style: objc2_app_kit::NSAlertStyle,
    title: &str,
    message: &str,
    buttons: &[&str],
) -> objc2_app_kit::NSModalResponse {
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;

    let _modal = crate::util::observability::ModalGuard::enter();
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(style);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    for button in buttons {
        alert.addButtonWithTitle(&NSString::from_str(button));
    }
    alert.runModal()
}

/// Show an error box and wait until the player closes it.
#[cfg(target_os = "linux")]
fn show_error(title: &str, message: &str) {
    use std::process::Command;

    let shown = match DialogTool::installed() {
        Some(DialogTool::Zenity) => Command::new("zenity")
            .args(["--error", "--no-markup", "--title=VERA20k"])
            .arg(format!("--text={title}\n\n{message}"))
            .status()
            .is_ok(),
        Some(DialogTool::Kdialog) => Command::new("kdialog")
            .args(["--title", "VERA20k", "--error"])
            .arg(format!("{title}\n\n{message}"))
            .status()
            .is_ok(),
        None => false,
    };
    if !shown {
        eprintln!("{title}\n\n{message}");
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn show_error(title: &str, message: &str) {
    eprintln!("{title}\n\n{message}");
}

/// Show a warning box on a thread of its own and return at once. It has no
/// owner window: one on the main thread, busy starting the game, would freeze
/// it. Unlike `show_error` it leaves the pointer alone: the game clips it only
/// once it has started (`input::cursor`), and hides it only over its own
/// window.
#[cfg(target_os = "windows")]
fn show_warning_beside(title: String, message: String) {
    let shown = std::thread::Builder::new()
        .name("warning box".to_owned())
        .spawn(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
            };

            let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (message, title) = (wide(&message), wide(&title));
            // SAFETY: both strings are NUL-terminated UTF-16 that outlive the
            // call; a null owner is a documented argument.
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
                );
            }
        });
    if let Err(error) = shown {
        log::warn!("Could not show the warning box: {error}");
    }
}

/// Show a warning box and return at once; a thread of its own waits for the
/// dialog program. The program gets no output of the game's, so whatever
/// waits on that output does not wait on the box too.
#[cfg(target_os = "linux")]
fn show_warning_beside(title: String, message: String) {
    use std::process::{Command, Stdio};

    let mut command = match DialogTool::installed() {
        Some(DialogTool::Zenity) => {
            let mut command = Command::new("zenity");
            command
                .args(["--warning", "--no-markup", "--title=VERA20k"])
                .arg(format!("--text={title}\n\n{message}"));
            command
        }
        Some(DialogTool::Kdialog) => {
            let mut command = Command::new("kdialog");
            command
                .args(["--title", "VERA20k", "--sorry"])
                .arg(format!("{title}\n\n{message}"));
            command
        }
        None => {
            eprintln!("{title}\n\n{message}");
            return;
        }
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let shown = std::thread::Builder::new()
        .name("warning box".to_owned())
        .spawn(move || {
            let _ = command.status();
        });
    if let Err(error) = shown {
        log::warn!("Could not show the warning box: {error}");
    }
}

/// AppKit shows an alert on the main thread only, which is busy starting the
/// game (Metal never offers a software renderer anyway); elsewhere stderr is
/// all there is.
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn show_warning_beside(title: String, message: String) {
    eprintln!("{title}\n\n{message}");
}

/// The desktop's dialog program: zenity (GNOME and most desktops) or kdialog
/// (KDE), run as a child process.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub enum DialogTool {
    Zenity,
    Kdialog,
}

#[cfg(target_os = "linux")]
impl DialogTool {
    /// The installed tool that suits this desktop: kdialog on KDE, else
    /// zenity, else kdialog.
    pub fn installed() -> Option<Self> {
        let installed = |program: &str| {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|folder| folder.join(program).is_file())
            })
        };
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "KDE"));
        if kde && installed("kdialog") {
            Some(Self::Kdialog)
        } else if installed("zenity") {
            Some(Self::Zenity)
        } else if installed("kdialog") {
            Some(Self::Kdialog)
        } else {
            None
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn a_worker_panic_shows_its_box_only_when_the_main_thread_re_raises_it() {
        let worker = Mutex::new(None);
        let report = "panicked at src/sim/parallel.rs:13:5:\nzone build failed".to_owned();
        // On the worker: no box (the random-map generator's death is survived).
        assert_eq!(note_panic(false, report.clone(), &worker), None);
        // Re-raised on main with the same payload: the worker's full report.
        let payload: Box<dyn Any + Send> = Box::new("zone build failed".to_owned());
        assert_eq!(reraised_panic_text(&*payload, &worker), report);
        // A survived worker death is not shown for a later, different panic.
        assert_eq!(
            note_panic(false, "panicked: generator died".into(), &worker),
            None
        );
        let other: Box<dyn Any + Send> = Box::new("frame hand-off failed");
        assert_eq!(
            reraised_panic_text(&*other, &worker),
            "frame hand-off failed"
        );
        // A main-thread panic still shows at once.
        assert_eq!(note_panic(true, report.clone(), &worker), Some(report));
    }

    #[test]
    fn marking_the_main_thread_classifies_early_startup_panics_as_fatal() {
        mark_main_thread();
        assert_eq!(MAIN_THREAD.get(), Some(&std::thread::current().id()));
        let worker = Mutex::new(None);
        let on_main = MAIN_THREAD.get() == Some(&std::thread::current().id());
        assert_eq!(
            note_panic(on_main, "early startup panic".to_owned(), &worker),
            Some("early startup panic".to_owned())
        );
        assert!(worker.lock().unwrap().is_none());
    }

    #[test]
    fn the_software_renderer_warning_names_the_renderer_and_what_to_do() {
        let (title, text) = software_renderer_message("Microsoft Basic Render Driver");
        assert!(!title.is_empty() && !title.contains("MISSING"), "{title}");
        assert!(text.contains("(Microsoft Basic Render Driver)"), "{text}");
        assert!(text.ends_with(&crate::i18n::tr(GRAPHICS_ADVICE)), "{text}");
    }

    #[test]
    fn the_refused_graphics_api_box_names_both_apis_and_the_line_to_remove() {
        let (title, text) = graphics_api_refused_message(wgpu::Backend::Gl, wgpu::Backend::Dx12);
        assert!(
            title.contains("OpenGL") && !title.contains("MISSING"),
            "{title}"
        );
        assert!(
            text.contains("OpenGL") && text.contains("DirectX 12"),
            "{text}"
        );
        assert!(
            text.contains("GraphicsAPI") && !text.contains('{'),
            "{text}"
        );
    }

    #[test]
    fn a_panic_after_the_device_was_lost_tells_about_the_driver() {
        let panic = "panicked at wgpu/src/util/device.rs:72:18:\nFailed to get mapped range \
                     for buffer created with mapped_at_creation"
            .to_owned();
        let (title, text) = crash_message(panic.clone(), None, None);
        assert_eq!(title, crate::i18n::tr("VERA:CrashTitle"));
        assert!(text.contains(&panic), "{text}");
        let driver = "Unexpected error variant (driver implementation is at fault)";
        let (title, text) = crash_message(panic.clone(), Some(driver), None);
        assert_eq!(title, crate::i18n::tr("VERA:GraphicsLostTitle"));
        assert!(text.ends_with(driver), "{text}");
        assert!(!text.contains("mapped_at_creation"), "{text}");
        assert!(!text.contains("DirectX 12"), "{text}");
        // Lost before startup finished on Vulkan: the next start's API is named.
        let (_, text) = crash_message(panic, Some(driver), Some(wgpu::Backend::Dx12));
        assert!(text.contains("DirectX 12"), "{text}");
    }

    #[test]
    fn the_graphics_lost_message_names_the_save_only_when_there() {
        let lost = GraphicsLost {
            error: "Device is lost".to_owned(),
            saved: Some("Skirmish Game".to_owned()),
            retry: None,
        };
        let (title, text) = graphics_lost_message(&lost);
        assert!(!title.is_empty() && !title.contains("MISSING"), "{title}");
        assert!(text.contains("\"Skirmish Game\""), "{text}");
        assert!(text.ends_with("Device is lost"), "{text}");
        let (_, text) = graphics_lost_message(&GraphicsLost {
            saved: None,
            ..lost
        });
        assert!(!text.contains("Skirmish Game"), "{text}");
    }

    #[cfg(target_os = "windows")]
    fn native_crash_test_info() -> crate::util::crash::CrashDialogInfo {
        crate::util::crash::CrashDialogInfo {
            crash_dir: std::path::PathBuf::from(r"logs\crashes\ra2-test"),
            exception_code: 0xC000_0005,
            exception_address: 0x1_CC2C_4000_002,
            thread_id: 22856,
            dump_status: 1,
            dump_size: 1_061_513,
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_crash_text_has_the_fault_dump_and_crash_directory() {
        let info = native_crash_test_info();
        let text = native_crash_text(&info);
        assert_eq!(text.heading, crate::i18n::tr("VERA:CrashDialogHeading"));
        assert!(
            !text.subtitle.is_empty() && !text.subtitle.contains('{'),
            "{}",
            text.subtitle
        );
        let NativeDialogContent::Crash {
            error_type_label,
            address_label,
            thread_label,
            dump_label,
            error_type,
            address,
            thread_id,
            dump_name,
            dump_size,
        } = &text.content
        else {
            panic!("native crash text must use the crash details layout");
        };
        let access = crate::i18n::tr("VERA:CrashErrorAccessViolation");
        assert!(error_type.contains(&access), "{error_type}");
        assert!(error_type.contains("0xC0000005"), "{error_type}");
        assert!(
            !error_type.contains('{'),
            "unfilled placeholder: {error_type}"
        );
        assert_eq!(address, "0x1CC2C4000002");
        assert_eq!(thread_id, "22856");
        assert_eq!(dump_name, "minidump.dmp");
        assert_eq!(dump_size.as_deref(), Some("1.01 MB"));
        assert_eq!(text.info_dir_leaf, "ra2-test");
        assert!(
            text.info_dir_parent.ends_with('\\'),
            "{}",
            text.info_dir_parent
        );
        assert!(!text.info_dir_leaf.is_empty());
        for value in [
            error_type_label,
            address_label,
            thread_label,
            dump_label,
            &text.info_dir_label,
            &text.copy,
            &text.copied,
            &text.open_info_dir,
            &text.privacy,
            &text.export_action,
            &text.close,
        ] {
            assert!(!value.is_empty() && !value.contains('{'), "{value}");
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_fatal_text_splits_the_heading_and_keeps_the_crash_folder() {
        let crash_dir = std::path::PathBuf::from(r"logs\crashes\ra2-test");
        let message = "VERA20k ran into an internal error and has to close.\n\npanicked at \
                       src\\render\\gpu.rs:1390:13:\nwgpu error\n\nThe log file has the \
                       details:\nlogs\\ra2.log";
        let text = native_fatal_text("VERA20k has stopped", message, Some(crash_dir.clone()));
        assert_eq!(text.heading, "VERA20k has stopped");
        assert_eq!(
            text.subtitle,
            "VERA20k ran into an internal error and has to close."
        );
        let NativeDialogContent::Fatal { body } = &text.content else {
            panic!("fatal text must use the wrapped message layout");
        };
        assert!(body.contains("panic"), "{body}");
        assert!(body.contains("wgpu error"), "{body}");
        assert!(body.contains("ra2.log"), "{body}");
        assert_eq!(text.info_dir, crash_dir);
        assert_eq!(text.info_dir_leaf, "ra2-test");
        assert!(!text.info_dir_parent.is_empty());
        for value in [
            &text.info_dir_label,
            &text.copy,
            &text.copied,
            &text.open_info_dir,
            &text.privacy,
            &text.export_action,
            &text.close,
        ] {
            assert!(!value.is_empty() && !value.contains('{'), "{value}");
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_fatal_text_without_a_crash_folder_or_paragraph_break_still_fits() {
        let text = native_fatal_text("VERA20k could not start", "startup failed", None);
        assert_eq!(text.subtitle, "");
        let NativeDialogContent::Fatal { body } = &text.content else {
            panic!("fatal text must use the wrapped message layout");
        };
        assert_eq!(body, "startup failed");
        assert!(text.info_dir.as_os_str().is_empty());
        assert!(text.info_dir_parent.is_empty());
        assert!(text.info_dir_leaf.is_empty());
        assert_eq!(
            split_fatal_message("first\n\nsecond\n\nthird"),
            ("first".to_owned(), "second\n\nthird".to_owned())
        );
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_crash_error_type_names_the_common_fatal_codes() {
        for code in [
            0xC000_0005u32,
            0xC000_0006,
            0xC000_001D,
            0xC000_008C,
            0xC000_0094,
            0xC000_0095,
            0xC000_0096,
            0xC000_00FD,
        ] {
            let text = native_error_type(code);
            assert!(
                text.contains(&format!("0x{code:08X}")) && !text.contains('{'),
                "{text}"
            );
        }
        let access = native_error_type(0xC000_0005);
        assert!(
            access.contains(&crate::i18n::tr("VERA:CrashErrorAccessViolation")),
            "{access}"
        );
        let unknown = native_error_type(0xDEAD_BEEF);
        assert!(
            unknown.contains(&crate::i18n::tr("VERA:CrashErrorUnknown")),
            "{unknown}"
        );
        assert!(unknown.contains("0xDEADBEEF"), "{unknown}");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_dump_line_reports_its_size_or_why_it_is_missing() {
        let mut info = native_crash_test_info();
        assert_eq!(
            native_dump_display(&info),
            ("minidump.dmp".to_owned(), Some("1.01 MB".to_owned()))
        );
        info.dump_status = 3;
        assert_eq!(
            native_dump_display(&info),
            (crate::i18n::tr("VERA:CrashDialogDumpTooLarge"), None)
        );
        info.dump_status = -1;
        assert_eq!(
            native_dump_display(&info),
            (crate::i18n::tr("VERA:CrashDialogDumpMissing"), None)
        );
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn native_dump_line_prefers_the_timeout_fallback_dump() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-dialog-fallback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("minidump-fallback.dmp"), [7u8; 1536]).unwrap();
        let mut info = native_crash_test_info();
        info.crash_dir = dir.clone();
        info.dump_status = -1;
        assert_eq!(
            native_dump_display(&info),
            (
                "minidump-fallback.dmp".to_owned(),
                Some("1.5 KB".to_owned())
            ),
            "a late helper failure must not hide the in-process fallback dump"
        );
        info.dump_status = 1;
        assert_eq!(
            native_dump_display(&info),
            (
                "minidump-fallback.dmp".to_owned(),
                Some("1.5 KB".to_owned())
            )
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn byte_sizes_and_paths_are_split_for_the_details_table() {
        assert_eq!(format_byte_size(0), "0 B");
        assert_eq!(format_byte_size(1023), "1023 B");
        assert_eq!(format_byte_size(1536), "1.5 KB");
        assert_eq!(format_byte_size(1_061_513), "1.01 MB");
        assert_eq!(format_byte_size(2 * 1024 * 1024 * 1024), "2.00 GB");

        let (parent, leaf) = split_path_lines(std::path::Path::new(
            r"F:\temp\vera20k-test6f\logs\crashes\ra2-20261224T143409Z-29556",
        ));
        assert_eq!(parent, r"F:\temp\vera20k-test6f\logs\crashes\");
        assert_eq!(leaf, "ra2-20261224T143409Z-29556");
        let (parent, leaf) = split_path_lines(std::path::Path::new("ra2-test"));
        assert!(parent.is_empty());
        assert_eq!(leaf, "ra2-test");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn export_summary_counts_the_package_and_its_size() {
        let report = crate::util::diagnostics::ExportReport {
            exported_to: std::path::PathBuf::from(r"logs\diagnostics-test.zip"),
            files: vec!["README.txt".to_owned(), "minidump.dmp".to_owned()],
            size_bytes: 1_061_513,
        };
        let summary = native_export_summary(&report);
        assert!(summary.contains('2'), "{summary}");
        assert!(summary.contains("1.01 MB"), "{summary}");
        assert!(!summary.contains('{'), "{summary}");
        assert_eq!(
            native_export_folder(&report),
            std::path::PathBuf::from("logs")
        );
    }

    #[test]
    fn export_result_message_reports_the_archive_or_failure() {
        let report = crate::util::diagnostics::ExportReport {
            exported_to: std::path::PathBuf::from("logs/diagnostics-test.zip"),
            files: vec!["README.txt".to_owned()],
            size_bytes: 12,
        };
        let (title, text) = export_result_message(Ok(report));
        assert!(!title.is_empty() && !title.contains("MISSING"), "{title}");
        assert!(text.contains("logs/diagnostics-test.zip"), "{text}");
        assert!(!text.contains('{'), "{text}");
        let (_, text) = export_result_message(Err("disk full".to_owned()));
        assert!(text.contains("disk full"), "{text}");
        assert!(!text.contains('{'), "{text}");
    }
}
