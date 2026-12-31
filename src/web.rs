//! Browser host boundary. App remains the owner of the frontend and match lifecycle.
pub(crate) use crate::render::graphics_loss;
pub(crate) mod loop_wake;
pub(crate) mod retail_reader;
#[cfg(feature = "wasm-threads")]
pub(crate) use vera20k_render::sim_worker;
pub(crate) use vera20k_app_leaf::web::{host, ime};

use std::cell::RefCell;
use wasm_bindgen::prelude::*;

// The host awaits `initThreadPool(workers)` after `init()`, before any
// simulation work. Without it the same package runs that work serially.
#[cfg(feature = "wasm-threads")]
pub use wasm_bindgen_rayon::init_thread_pool;

// Thread-locals because the JS host reaches the game only through the
// `#[wasm_bindgen]` exports below, free functions with no receiver, and the
// values they hand over (the canvas, JS callbacks, the audio players built on
// Web Audio nodes, the winit proxy) are `!Send` JS handles that live on the
// browser's main thread, the only thread that runs these exports and `App`.
// `App` and the audio code take them from here; nothing else holds them.
thread_local! {
    static WRITE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static REMOVE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static LIFECYCLE: RefCell<crate::browser_lifecycle::Lifecycle> = RefCell::new(Default::default());
    static ON_LIFECYCLE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    /// `spawn_leave()` / `spawn_resign()` requests for the running launch.
    static SPAWN_ACTIONS: RefCell<std::collections::VecDeque<crate::app::SpawnAction>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
    static MUSIC: RefCell<Option<crate::audio::music::MusicPlayer>> = const { RefCell::new(None) };
    /// A file arriving in parts (`import_begin`, `import_part`).
    static PENDING: RefCell<Option<PendingImport>> = const { RefCell::new(None) };
    static SFX: RefCell<Option<crate::audio::sfx::SfxPlayer>> = const { RefCell::new(None) };
}

/// Set the Lock Cursor option (`[VERA] LockCursorInMatch=`) on or off over
/// what the player saved, and save it so (`None`: leave the saved choice): a
/// launcher holding the pointer during a match for its players. Call before
/// starting.
#[wasm_bindgen]
pub fn set_lock_cursor_override(on: Option<bool>) {
    host::set_lock_cursor_override(on);
}

pub(crate) use host::{status, wake};
pub(crate) use crate::render::web_host::canvas;

#[wasm_bindgen(module = "/src/web/screenshot.js")]
extern "C" {
    #[wasm_bindgen(js_name = downloadCanvasScreenshot)]
    fn download_canvas_screenshot(canvas: &web_sys::HtmlCanvasElement);
}

/// The Web equivalent of the retail screenshot hotkey: download the actual
/// composed canvas as PNG; the desktop's synchronous PCX readback is separate.
pub(crate) fn download_screenshot() {
    download_canvas_screenshot(&canvas());
}

/// Install before starting. Receives structured match-ended, engine-exited,
/// and engine-error objects. Callback exceptions never veto engine shutdown.
#[wasm_bindgen]
pub fn set_lifecycle_callback(callback: js_sys::Function) {
    ON_LIFECYCLE.with(|slot| *slot.borrow_mut() = Some(callback));
}

fn emit_lifecycle(event: Option<serde_json::Value>) {
    let Some(event) = event else { return };
    // Release Rust borrows before calling user JS: it may register a callback
    // or attempt another launch synchronously.
    let callback = ON_LIFECYCLE.with(|slot| slot.borrow().clone());
    if let Some(callback) = callback {
        // Also reached from the panic hook, where a second panic would abort.
        let Ok(value) = js_sys::JSON::parse(&event.to_string()) else {
            return;
        };
        if let Err(error) = callback.call1(&JsValue::NULL, &value) {
            log::error!("Host lifecycle callback failed: {error:?}");
        }
    }
}

/// The graphics could not be built again after the browser lost the WebGL
/// context (`App::recover_graphics`): the host reloads the page and returns
/// to the match. The engine keeps its match, undrawn, until then.
pub(crate) fn graphics_lost(reason: &str) {
    emit_lifecycle(Some(serde_json::json!({ "type": "graphics-lost", "error": reason })));
}

pub(crate) fn match_started() {
    LIFECYCLE.with(|slot| slot.borrow_mut().match_started());
}

pub(crate) fn match_running() -> bool {
    LIFECYCLE.with(|slot| slot.borrow().match_running())
}

pub(crate) fn match_ended(report: serde_json::Value) {
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().match_ended(report)));
}

pub(crate) fn request_exit(error: Option<&str>) {
    LIFECYCLE.with(|slot| slot.borrow_mut().request_exit(error));
}

/// Called only once the external launch's network cleanup is finished.
/// The caller exits the event loop immediately after these notifications.
pub(crate) fn spawn_finished(report: &str) {
    if LIFECYCLE.with(|slot| slot.borrow().external_finished()) {
        return;
    }
    let report_value = serde_json::from_str(report).expect("launch report JSON");
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().finish_external(report_value)));
    SPAWN_ACTIONS.with(|actions| actions.borrow_mut().clear());
    // Retained as a result notification for older launchers; repeat launches
    // now require a new page/instance.
    status(&format!("spawn:finished:{report}"));
}

pub(crate) fn engine_exited() {
    crate::audio::web_output::pause();
    remove_spawn_files();
    ime::remove();
    MUSIC.with(|slot| slot.borrow_mut().take());
    SFX.with(|slot| slot.borrow_mut().take());
    host::clear_wake_proxy();
    crate::render::web_host::set_canvas(None);
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().exited()));
}

/// The next `spawn_leave()` / `spawn_resign()` request, oldest first.
pub(crate) fn take_spawn_action() -> Option<crate::app::SpawnAction> {
    SPAWN_ACTIONS.with(|actions| actions.borrow_mut().pop_front())
}

fn request_spawn_action(action: crate::app::SpawnAction) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().spawn_running()) {
        return Err(JsValue::from_str("No start_spawn launch is running"));
    }
    SPAWN_ACTIONS.with(|actions| actions.borrow_mut().push_back(action));
    host::wake();
    Ok(())
}

/// docs/en/spawn.md "Scripted leave and resign": leave the running multiplayer
/// launch as the abort box's Leave does (on the score screen: Continue).
/// The request waits while the match loads or an outcome is being shown.
#[wasm_bindgen]
pub fn spawn_leave() -> Result<(), JsValue> {
    request_spawn_action(crate::app::SpawnAction::Leave)
}

/// docs/en/spawn.md "Scripted leave and resign": resign the running multiplayer
/// launch as the abort box's Observe does (the local House is destroyed and
/// the player keeps watching); ignored when the box offers no Observe.
#[wasm_bindgen]
pub fn spawn_resign() -> Result<(), JsValue> {
    request_spawn_action(crate::app::SpawnAction::Resign)
}

#[wasm_bindgen(start)]
pub fn initialize() {
    console_error_panic_hook::set_once();
    let console = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let error = format!("Runtime error: {info}");
        crate::util::logging::append_memory_log(&format!("[panic] {error}"));
        // A worker reaches neither the host nor the page: its message waits
        // for the main thread, which panics with it (`SimHost`).
        #[cfg(feature = "wasm-threads")]
        if web_sys::window().is_none() {
            sim_worker::note_worker_panic(&info.to_string());
            console(info);
            return;
        }
        // A panic need not reach ApplicationHandler::exiting. Best effort
        // notification must not recursively borrow a lifecycle operation.
        let event = LIFECYCLE.with(|slot| {
            slot.try_borrow_mut()
                .ok()
                .and_then(|mut state| state.fatal(&error))
        });
        crate::audio::web_output::shutdown();
        emit_lifecycle(event);
        status(&error);
        console(info);
    }));
    let _ = crate::util::logging::init_memory_logger("info", browser_console_line);
    // The page's first status lines come before the engine reads its
    // settings: they follow the browser's languages until then.
    crate::i18n::init(None, None);
    // Pool workers share the files imported by the page. Fetch once while
    // the player picks the game folder; the host awaits fonts_ready().
    if web_sys::window().is_some() {
        let _ = fonts_ready();
    }
    crate::util::file_system::set_persistence_callbacks(
        |path, bytes, modified_ms| {
            WRITE.with(|slot| {
                if !path.starts_with("/saves/") {
                    return;
                }
                if let Some(callback) = slot.borrow().as_ref() {
                    if let Err(error) = callback.call3(
                        &JsValue::NULL,
                        &path.into(),
                        &js_sys::Uint8Array::from(bytes),
                        &(modified_ms as f64).into(),
                    ) {
                        log::error!("Host persistence callback failed: {error:?}");
                    }
                }
            })
        },
        |path| {
            REMOVE.with(|slot| {
                if !path.starts_with("/saves/") {
                    return;
                }
                if let Some(callback) = slot.borrow().as_ref() {
                    let _ = callback.call1(&JsValue::NULL, &path.into());
                }
            })
        },
    );
}

fn browser_console_line(line: &str) {
    web_sys::console::log_1(&JsValue::from_str(line));
}

/// The browser build's bounded in-memory log text for the page's diagnostics
/// and error UI. It never reads a local file or creates crash directories.
#[wasm_bindgen]
pub fn wasm_log_text() -> String {
    crate::util::logging::memory_log_text()
}

#[wasm_bindgen]
pub fn clear_wasm_log() {
    crate::util::logging::clear_memory_log();
}

fn relative_path(name: &str) -> Result<(), JsValue> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(['\\', ':', '\0'])
        || name
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return Err(JsValue::from_str("Expected a relative resource path"));
    }
    Ok(())
}

/// Where the retail files are, the browser's fixed asset root.
const RETAIL_DIRECTORY: &str = "/retail";

/// Open the retail files the next games read, on demand, from the page's
/// origin private file system. `files` is a JS array of `[name, handle]`
/// pairs: `name` a relative resource path (e.g. "ra2md.mix",
/// "Taunts/TAUAM05.WAV"), `handle` an OPFS `FileSystemFileHandle`. Resolves
/// once every file is open and its size known; rejects with an Error whose
/// message starts with "in_use:" when a file is held by another page (OPFS
/// sync access handles are exclusive), else with the browser's error. A
/// second call (before a start, or after the engine exited) closes the
/// previous files first. Fails after the engine started. The engine never
/// fetches retail assets.
#[wasm_bindgen]
pub fn mount_retail(files: js_sys::Array) -> js_sys::Promise {
    let error = |error: JsValue| {
        let message = error.as_string().unwrap_or_default();
        js_sys::Promise::reject(&js_sys::Error::new(&message).into())
    };
    if let Err(refused) = idle("Mount game resources") {
        return error(refused);
    }
    let mut paths = Vec::with_capacity(files.length() as usize);
    let handles = js_sys::Array::new();
    for pair in files.iter() {
        let Some((name, handle)) = pair
            .dyn_ref::<js_sys::Array>()
            .and_then(|pair| Some((pair.get(0).as_string()?, pair.get(1))))
        else {
            return error(JsValue::from_str("Expected [name, handle] pairs"));
        };
        if let Err(refused) = relative_path(&name) {
            return error(refused);
        }
        paths.push(std::path::PathBuf::from(format!(
            "{RETAIL_DIRECTORY}/{name}"
        )));
        handles.push(&handle);
    }
    retail_reader::mount(paths, handles)
}

/// Directory standing in for the desktop launcher's cwd: spawn.ini and the
/// client map beside it (docs/en/spawn.md).
const SPAWN_DIRECTORY: &str = "/spawn";

/// Import a file an external launch references, such as its client map.
#[wasm_bindgen]
pub fn import_spawn_file(name: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    relative_path(name)?;
    if !LIFECYCLE.with(|slot| slot.borrow().idle()) {
        return Err(JsValue::from_str(
            "Import launch files before starting or after the engine exited",
        ));
    }
    crate::util::file_system::import_file(format!("{SPAWN_DIRECTORY}/{name}"), bytes);
    Ok(())
}

/// One plain folder in the browser's in-memory Mods directory.
fn mod_folder(folder: &str) -> Result<(), JsValue> {
    if folder.is_empty()
        || folder.len() > 64
        || folder.starts_with('.')
        || folder.contains(['/', '\\', ':', '"', '\0'])
        || folder.chars().any(char::is_control)
    {
        return Err(JsValue::from_str("Expected a mod folder name"));
    }
    Ok(())
}

fn idle(what: &str) -> Result<(), JsValue> {
    if LIFECYCLE.with(|slot| slot.borrow().idle()) {
        Ok(())
    } else {
        Err(JsValue::from_str(&format!(
            "{what} before starting or after the engine exited"
        )))
    }
}

fn mod_path(folder: &str, name: &str) -> String {
    format!("{}/{folder}/{name}", crate::util::config::WEB_MODS_DIR)
}

/// Import one file of a mod into the in-memory Mods folder, as `name` inside
/// its folder. Between launches, as launch files are: a page plays one mod
/// in one game and another in the next (`set_mod`, `remove_mod`).
#[wasm_bindgen]
pub fn import_mod_file(folder: &str, name: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    mod_folder(folder)?;
    relative_path(name)?;
    idle("Import mod files")?;
    crate::util::file_system::import_file(mod_path(folder, name), bytes);
    Ok(())
}

/// Drop a mod's files from engine memory, before importing another. Returns
/// how many went. wasm memory does not shrink, but the next import reuses it.
#[wasm_bindgen]
pub fn remove_mod(folder: &str) -> Result<u32, JsValue> {
    mod_folder(folder)?;
    idle("Remove mod files")?;
    if crate::util::config::web_mod().as_deref() == Some(folder) {
        crate::util::config::set_web_mod(None);
    }
    let path = format!("{}/{folder}", crate::util::config::WEB_MODS_DIR);
    Ok(crate::util::file_system::forget_tree(path) as u32)
}

/// The launcher's content decoder (`vera:decoder@1.0`) and the session blob it reads its keys
/// from, for the encrypted maps and mods the next games and probes read: call it before them,
/// between launches as other imports. A later call replaces the decoder and its keys.
#[wasm_bindgen]
pub fn set_content_decoder(decoder: Vec<u8>, session: Vec<u8>) -> Result<(), JsValue> {
    idle("Set the content decoder")?;
    crate::app::content_decoder::install_replacing(crate::util::content_crypt::Handoff {
        decoder,
        session,
    })
    .map_err(|message| JsValue::from_str(&message))
}

/// The mod the next `start_spawn`, `start_game` or `probe` plays: a folder
/// imported with `import_mod_file`, or none for the original game. It reads
/// as VERA.INI's `[Paths] Mod` does on the desktop (app::mods).
#[wasm_bindgen]
pub fn set_mod(folder: Option<String>) -> Result<(), JsValue> {
    if let Some(folder) = &folder {
        mod_folder(folder)?;
    }
    idle("Choose the mod")?;
    crate::util::config::set_web_mod(folder);
    Ok(())
}

/// A bot's place in the in-memory Bots folder, for a name a launch may give
/// it (`skirmish_launch::valid_bot_file_name`).
fn bot_path(name: &str) -> Result<String, JsValue> {
    if !crate::skirmish_launch::valid_bot_file_name(name) {
        return Err(JsValue::from_str("Expected a bot file name"));
    }
    Ok(format!("{}/{name}", crate::util::config::WEB_BOTS_DIR))
}

/// Import a bot module (RFC 0001 6j, docs/en/spawn.md "Bot seats") into the
/// in-memory Bots folder, where the Skirmish page, `probe`'s `bots` and a
/// launch's `[HouseBots]` find it. Between launches, as launch files are; a
/// page keeps its bots itself and imports them again after a reload.
#[wasm_bindgen]
pub fn import_bot_file(name: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    let path = bot_path(name)?;
    if bytes.len() > crate::bot_files::MAX_BOT_BYTES {
        return Err(JsValue::from_str(&format!(
            "A bot file holds at most {} bytes",
            crate::bot_files::MAX_BOT_BYTES
        )));
    }
    idle("Import bot files")?;
    crate::util::file_system::import_file(path, bytes);
    Ok(())
}

/// Drop a bot from engine memory. Returns whether the folder held it.
#[wasm_bindgen]
pub fn remove_bot_file(name: &str) -> Result<bool, JsValue> {
    let path = bot_path(name)?;
    idle("Remove bot files")?;
    Ok(crate::util::file_system::forget_tree(path) > 0)
}

/// A file being imported in parts: its place and its bytes so far.
struct PendingImport {
    path: String,
    bytes: std::sync::Arc<[std::mem::MaybeUninit<u8>]>,
    filled: usize,
}

/// The largest file `import_begin` takes: under 2 GiB, as no game or mod
/// file comes near.
const MAX_IMPORT_BYTES: f64 = 2_147_483_647.0;

/// Begin importing a file in parts, so a large one need not be held whole in
/// the page as well: `kind` is "spawn" (as `import_spawn_file`) or
/// "mod:<folder>" (as `import_mod_file`). The engine
/// sets aside `length` bytes at once; `import_part` fills them in order and
/// the last part stores the file. A new begin drops an unfinished one.
#[wasm_bindgen]
pub fn import_begin(kind: &str, name: &str, length: f64) -> Result<(), JsValue> {
    relative_path(name)?;
    if !length.is_finite() || length < 0.0 || length > MAX_IMPORT_BYTES || length.fract() != 0.0 {
        return Err(JsValue::from_str("Expected a file length"));
    }
    let path = match kind {
        "spawn" => {
            idle("Import launch files")?;
            format!("{SPAWN_DIRECTORY}/{name}")
        }
        _ => {
            let folder = kind
                .strip_prefix("mod:")
                .ok_or_else(|| JsValue::from_str("Expected spawn or mod:<folder>"))?;
            mod_folder(folder)?;
            idle("Import mod files")?;
            mod_path(folder, name)
        }
    };
    PENDING.with(|slot| *slot.borrow_mut() = None);
    if !crate::util::file_system::room_for_shared(length as usize) {
        return Err(JsValue::from_str("Not enough memory for this file"));
    }
    let pending = PendingImport {
        path,
        bytes: std::sync::Arc::new_uninit_slice(length as usize),
        filled: 0,
    };
    if pending.bytes.is_empty() {
        finish_import(pending);
    } else {
        PENDING.with(|slot| *slot.borrow_mut() = Some(pending));
    }
    Ok(())
}

/// The next part of the file `import_begin` started. Returns whether the
/// file is now whole and imported.
#[wasm_bindgen]
pub fn import_part(bytes: &[u8]) -> Result<bool, JsValue> {
    let done = PENDING.with(|slot| -> Result<bool, JsValue> {
        let mut slot = slot.borrow_mut();
        let pending = slot
            .as_mut()
            .ok_or_else(|| JsValue::from_str("No import begun"))?;
        let end = pending.filled + bytes.len();
        let Some(target) = std::sync::Arc::get_mut(&mut pending.bytes)
            .and_then(|all| all.get_mut(pending.filled..end))
        else {
            *slot = None;
            return Err(JsValue::from_str("A part runs past the file's length"));
        };
        for (to, from) in target.iter_mut().zip(bytes) {
            to.write(*from);
        }
        pending.filled = end;
        Ok(end == pending.bytes.len())
    })?;
    if done {
        if let Some(pending) = PENDING.with(|slot| slot.borrow_mut().take()) {
            finish_import(pending);
        }
    }
    Ok(done)
}

fn finish_import(pending: PendingImport) {
    debug_assert_eq!(pending.filled, pending.bytes.len());
    // SAFETY: every byte was written, in order, before the import finished.
    let bytes = unsafe { pending.bytes.assume_init() };
    crate::util::file_system::import_shared(pending.path, bytes);
}

/// One launch's map and spawn.ini, which holds its tokens, end with it.
fn remove_spawn_files() {
    let Ok(entries) = crate::util::file_system::read_dir(SPAWN_DIRECTORY) else {
        return;
    };
    for entry in entries.flatten() {
        let _ = crate::util::file_system::remove_file(entry.path());
    }
}

/// Install durability callbacks before starting. A callback queues asynchronous host storage;
/// a successful engine write means the in-memory write completed, not that storage was flushed.
#[wasm_bindgen]
pub fn set_persistence_callbacks(write: js_sys::Function, remove: js_sys::Function) {
    WRITE.with(|slot| *slot.borrow_mut() = Some(write));
    REMOVE.with(|slot| *slot.borrow_mut() = Some(remove));
}

/// Install before starting to receive each closed replay segment as `(name, bytes)`.
/// Persistence is separate: whatever its callbacks report must be restorable.
#[wasm_bindgen]
pub fn set_replay_callback(callback: js_sys::Function) {
    host::set_replay_callback(callback);
}

#[wasm_bindgen]
pub fn restore_user_file(path: &str, bytes: Vec<u8>, modified_ms: f64) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().idle()) {
        return Err(JsValue::from_str(
            "Restore user data before starting or after the engine exited",
        ));
    }
    // Builds that sent replays through the persistence callback left them in
    // hosts' storage. Refusing one would abort that host's whole restore.
    if path.starts_with("/replays/") {
        return Ok(());
    }
    if !path.starts_with("/saves/") {
        return Err(JsValue::from_str("User data must be below /saves/"));
    }
    relative_path(&path[1..])?;
    if !modified_ms.is_finite() || modified_ms < 0.0 || modified_ms > 8_640_000_000_000_000.0 {
        return Err(JsValue::from_str("Invalid file timestamp"));
    }
    crate::util::file_system::restore_file(path, bytes, modified_ms as u64);
    Ok(())
}

/// Call synchronously from the user's Start click, before asynchronous file/storage work.
#[wasm_bindgen]
pub fn prepare_audio() -> Result<(), JsValue> {
    MUSIC.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = crate::audio::music::MusicPlayer::new();
        }
    });
    SFX.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = crate::audio::sfx::SfxPlayer::new();
        }
    });
    if MUSIC.with(|slot| slot.borrow().is_some()) && SFX.with(|slot| slot.borrow().is_some()) {
        Ok(())
    } else {
        Err(JsValue::from_str(&crate::i18n::tr(
            "VERA:BrowserAudioUnavailable",
        )))
    }
}

pub(crate) fn take_music_output() -> Option<crate::audio::music::MusicPlayer> {
    MUSIC.with(|slot| slot.borrow_mut().take())
}
pub(crate) fn take_sfx_output() -> Option<crate::audio::sfx::SfxPlayer> {
    SFX.with(|slot| slot.borrow_mut().take())
}

/// Wait for launch resources, including the fonts used for the first draw
/// and the packaged ice terrain. A missing font rejects the promise. A
/// missing terrain file affects only a map that requests the ice tiles.
#[wasm_bindgen]
pub fn fonts_ready() -> js_sys::Promise {
    use crate::assets::ice_pack::{DIRECTORY, FILE_NAMES};
    use wasm_bindgen_futures::JsFuture;
    thread_local! {
        static READY: std::cell::OnceCell<js_sys::Promise> = const { std::cell::OnceCell::new() };
    }
    READY.with(|ready| {
        ready
            .get_or_init(|| {
                let fonts = crate::render::text_engine::web_fonts::preload();
                let terrain = FILE_NAMES.map(|name| {
                    let path = format!("{DIRECTORY}/{name}");
                    let response =
                        JsFuture::from(crate::render::web_host::fetch_package_file(&path, true));
                    (path, response)
                });
                wasm_bindgen_futures::future_to_promise(async move {
                    for (path, response) in terrain {
                        match response.await {
                            Ok(data) => crate::util::file_system::import_file(
                                format!("/{path}"),
                                data.unchecked_into::<js_sys::Uint8Array>().to_vec(),
                            ),
                            Err(error) => log::warn!("Could not fetch packaged {path}: {error:?}"),
                        }
                    }
                    fonts.await
                })
            })
            .clone()
    })
}

#[wasm_bindgen]
pub fn start_game(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
) -> Result<(), JsValue> {
    run(
        canvas,
        on_status,
        crate::app::App::new(
            crate::app::frontend::startup_options::RetailStartupOptions::default(),
        ),
        false,
    )
}

/// Start directly into spawn.ini's match. Its match-ended callback is
/// followed by engine-exited; once that has returned, another launch may
/// import its files and call this again. A panic requires a new instance.
#[wasm_bindgen]
pub fn start_spawn(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
    spawn_ini: String,
) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().may_start(true)) {
        return Err(JsValue::from_str(&crate::i18n::tr(
            "VERA:GameAlreadyStarted",
        )));
    }
    let request = read_spawn(spawn_ini)?;
    let mut app = crate::app::App::new(
        crate::app::frontend::startup_options::RetailStartupOptions::default(),
    );
    app.set_spawn_request(request);
    run(canvas, on_status, app, true)
}

/// Watch the recording `import_spawn_file` imported as `name`: a `.vrep` file,
/// or a JSON log whose map lies beside it. The desktop's `--replay` in a page.
/// It ends and starts again as a `start_spawn` launch does. A file that is not
/// a readable recording is refused before anything starts. One made with other
/// rules or another version loads its map, then says why it cannot play.
#[wasm_bindgen]
pub fn start_replay(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
    name: &str,
) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().may_start(true)) {
        return Err(JsValue::from_str(&crate::i18n::tr(
            "VERA:GameAlreadyStarted",
        )));
    }
    relative_path(name)?;
    let path = std::path::PathBuf::from(format!("{SPAWN_DIRECTORY}/{name}"));
    let request =
        crate::app::frontend::launch::ReplayLaunchRequest::open(&path, RETAIL_DIRECTORY.into())
            .map_err(|error| JsValue::from_str(&format!("{error:#}")))?;
    run(
        canvas,
        on_status,
        crate::app::App::new_replay(request),
        true,
    )
}

/// Whether `start_spawn` may run now: before the first launch and after a
/// clean exit, not while a game runs, after `start_game` or after a panic.
#[wasm_bindgen]
pub fn can_start_spawn() -> bool {
    LIFECYCLE.with(|slot| slot.borrow().may_start(true))
}

fn read_spawn(
    spawn_ini: String,
) -> Result<crate::app::frontend::spawn_ini::SpawnRequest, JsValue> {
    let path = format!("{SPAWN_DIRECTORY}/spawn.ini");
    crate::util::file_system::import_file(&path, spawn_ini.into_bytes());
    crate::app::frontend::spawn_ini::SpawnRequest::read(std::path::Path::new(&path))
        .map_err(|error| JsValue::from_str(&format!("{error:#}")))
}

/// docs/en/spawn.md "Version": the same JSON line as desktop `vera20k --version`
/// (the build's `version` and `build_identity`). It needs no retail files and
/// no running engine.
#[wasm_bindgen]
pub fn version() -> String {
    serde_json::to_string(&crate::app::spawn_probe::version_report())
        .expect("a version report serializes")
}

/// docs/en/spawn.md "Probe": the same report as desktop `vera20k --probe`, as a
/// JSON string, from the retail files mounted with `mount_retail` and, when
/// `map_name` is given, the launch file imported with `import_spawn_file`.
/// It needs no running engine: call it before `start_game`/`start_spawn` or
/// after exit. It loads the rules synchronously (seconds).
#[wasm_bindgen]
pub fn probe(map_name: Option<String>) -> Result<String, JsValue> {
    let error = |error: anyhow::Error| JsValue::from_str(&format!("{error:#}"));
    let map = match map_name {
        Some(name) => {
            relative_path(&name)?;
            let path = format!("{SPAWN_DIRECTORY}/{name}");
            if !crate::util::file_system::is_file(&path) {
                return Err(JsValue::from_str(&format!("map not found: {name}")));
            }
            Some(path)
        }
        None => None,
    };
    let config = crate::util::config::GameConfig::load().map_err(error)?;
    let profile = crate::app::spawn_probe::existing_profile(config.paths.settings_dir());
    crate::app::spawn_probe::init_probe_language(config.paths.settings_dir(), &profile, None);
    let report = crate::app::spawn_probe::probe(
        &config,
        profile.personal_rules(),
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        map.as_deref(),
        // The mod `set_mod` chose, as VERA.INI names it on the desktop.
        crate::app::mods::launch_mod(&config.paths, None)
            .map_err(|message| JsValue::from_str(&message))?,
        // The extension settings the browser's VERA.INI holds, as its start reads them.
        profile.ares(),
        profile.kratos(),
        profile.phobos(),
        None,
    )
    .map_err(error)?;
    serde_json::to_string(&report).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// docs/en/spawn.md "Start probe": the same report as desktop
/// `vera20k --probe --start`, as a JSON string, for the launch file imported
/// as `spawn_name` with `import_spawn_file` beside its map, read as a preview
/// (its transport is not read), from the retail files mounted with
/// `mount_retail` and the mod `set_mod` chose. Like `probe`, it needs no
/// running engine and loads the rules synchronously (seconds).
#[wasm_bindgen]
pub fn probe_start(spawn_name: String) -> Result<String, JsValue> {
    let error = |error: anyhow::Error| JsValue::from_str(&format!("{error:#}"));
    relative_path(&spawn_name)?;
    let path = format!("{SPAWN_DIRECTORY}/{spawn_name}");
    if !crate::util::file_system::is_file(&path) {
        return Err(JsValue::from_str(&format!(
            "launch file not found: {spawn_name}"
        )));
    }
    let request =
        crate::app::frontend::spawn_ini::SpawnRequest::read_preview(std::path::Path::new(&path))
            .map_err(error)?;
    let config = crate::util::config::GameConfig::load().map_err(error)?;
    let profile = crate::app::spawn_probe::existing_profile(config.paths.settings_dir());
    crate::app::spawn_probe::init_probe_language(config.paths.settings_dir(), &profile, None);
    let report = crate::app::spawn_probe::start_probe(
        &config,
        &profile,
        crate::app::mods::launch_mod(&config.paths, None)
            .map_err(|message| JsValue::from_str(&message))?,
        None,
        None,
        request,
    )
    .map_err(error)?;
    serde_json::to_string(&report).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// docs/en/spawn.md "Art check": the same report as desktop
/// `vera20k --probe --art-check`, as a JSON string, from the retail files
/// mounted with `mount_retail` and the mod `set_mod` chose. It needs no
/// running engine and loads the rules once per theater (seconds).
#[wasm_bindgen]
pub fn probe_art() -> Result<String, JsValue> {
    let error = |error: anyhow::Error| JsValue::from_str(&format!("{error:#}"));
    let config = crate::util::config::GameConfig::load().map_err(error)?;
    let profile = crate::app::spawn_probe::existing_profile(config.paths.settings_dir());
    crate::app::spawn_probe::init_probe_language(config.paths.settings_dir(), &profile, None);
    let report = crate::app::spawn_probe::art_probe(
        &config,
        &profile,
        crate::app::mods::launch_mod(&config.paths, None)
            .map_err(|message| JsValue::from_str(&message))?,
        None,
        None,
    )
    .map_err(error)?;
    serde_json::to_string(&report).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// docs/en/spawn.md "Random maps": the random map a share code (`VR1-…`) or
/// `.SED` text describes, made from the retail files mounted with
/// `mount_retail` (never a mod), as `{ report, bytes }`: `report` is the JSON
/// line desktop `vera20k --generate-map` prints, `bytes` the map file. It
/// rejects with an Error saying what is wrong. It needs no running engine.
/// It runs here (seconds), on the threaded package too: only the page's
/// thread reads the retail files (`retail_reader`).
#[wasm_bindgen(unchecked_return_type = "Promise<{ report: string; bytes: Uint8Array }>")]
pub fn generate_map(input: String) -> js_sys::Promise {
    let map = crate::util::config::GameConfig::load()
        .and_then(|config| crate::app::random_map_file::generate_from_game(&config, None, &input))
        .map_err(|error| format!("{error:#}"));
    match generated_map(map) {
        Ok(map) => js_sys::Promise::resolve(&map),
        Err(error) => js_sys::Promise::reject(&error),
    }
}

/// `generate_map`'s resolved value, or the Error it rejects with.
fn generated_map(
    map: Result<crate::app::random_map_file::RandomMapFile, String>,
) -> Result<JsValue, JsValue> {
    let map = map.map_err(|error| js_sys::Error::new(&error))?;
    let report = serde_json::to_string(&map.report)
        .map_err(|error| js_sys::Error::new(&error.to_string()))?;
    let value = js_sys::Object::new();
    js_sys::Reflect::set(&value, &"report".into(), &report.into())?;
    js_sys::Reflect::set(
        &value,
        &"bytes".into(),
        &js_sys::Uint8Array::from(map.bytes.as_slice()),
    )?;
    Ok(value.into())
}

fn run(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
    app: crate::app::App,
    external: bool,
) -> Result<(), JsValue> {
    use winit::platform::web::EventLoopExtWebSys;
    if !LIFECYCLE.with(|slot| slot.borrow().may_start(external)) {
        return Err(JsValue::from_str(&crate::i18n::tr(
            "VERA:GameAlreadyStarted",
        )));
    }
    if !crate::render::text_engine::web_fonts::preloads_arrived() {
        return Err(JsValue::from_str("Await fonts_ready() before starting"));
    }
    if retail_reader::mounting() {
        return Err(JsValue::from_str("Await mount_retail() before starting"));
    }
    let event_loop =
        winit::event_loop::EventLoop::new().map_err(|e| JsValue::from_str(&e.to_string()))?;
    // The Lock Cursor option moves the game's cursor from the mouse's motion while the
    // page holds the pointer (`PlatformState::move_locked_cursor`), also while the chat
    // box rather than the canvas has the focus.
    event_loop.listen_device_events(winit::event_loop::DeviceEvents::Always);
    LIFECYCLE
        .with(|slot| slot.borrow_mut().start(external))
        .map_err(|error| JsValue::from_str(&error))?;
    host::set_wake_proxy(event_loop.create_proxy());
    crate::render::web_host::set_canvas(Some(canvas));
    host::set_status_callback(on_status);
    status(&crate::i18n::tr("VERA:StartingEngine"));
    event_loop.spawn_app(loop_wake::PacedApp::new(app));
    Ok(())
}
