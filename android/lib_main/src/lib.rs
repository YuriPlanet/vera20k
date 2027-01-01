// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Android entry point for the VERA20k client.
//!
//! Android never runs `main`. `GameActivity` calls into the cdylib through
//! `initializeNativeCode` (the activity loads `libvera20k_android.so` before
//! `onCreate`), so the process starts here instead. Everything
//! platform-specific that has to happen before the first window — the working
//! directory, logging, panic reporting — runs in this order and then hands over
//! to `vera20k::entry`, the same start-up the desktop binary uses.
//!
//! One process gets one `android_main` call per activity creation; the activity
//! is destroyed and recreated on rotation, a locale change or a configuration
//! change the manifest does not absorb. `EventLoop` can be built only once per
//! process (winit keeps it in a static), so a second call must not reach
//! `EventLoop::builder()` — see the guard below. Killing the process on that
//! path is deliberate for the first milestone: a stale surface is a black
//! screen, while a restart is recoverable. P5 replaces it with real
//! suspend/resume handling.
#![cfg(target_os = "android")]

use android_activity::AndroidApp;
use jni::JavaVM;
use jni::objects::{JObject, JString};
use jni::sys::jstring;
use winit::platform::android::EventLoopBuilderExtAndroid;

mod map_picture;
mod touch_hud;

/// Run `f` with the activity this process belongs to.
///
/// The picks go through `ndk_context`'s raw pointers rather than
/// `AndroidApp`'s own helpers: the engine calls this from inside winit's event
/// callback, where android-activity's activity lock is already held, and taking
/// it again would deadlock the loop.
fn with_activity<R>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> R) -> Option<R> {
    let context = ndk_context::android_context();
    // SAFETY: android-activity published both handles at start-up and keeps the
    // Java VM alive for the process's lifetime; the activity reference is a JNI
    // global reference the loader owns.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    // SAFETY: the activity handle is the loader's JNI global reference above.
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    // android_main stays attached to the VM for the whole event loop. In
    // particular, each Mod picker poll returns a local String, even when empty.
    env.with_local_frame(16, |env| Ok::<_, jni::errors::Error>(f(env, &activity)))
        .ok()
}

/// Start the `:mappic` helper service (`VeraActivity.startMapPicture`), which
/// draws the request the menus wrote (`app::map_picture::HELPER_REQUEST`).
fn mappic_start() -> bool {
    with_activity(|env, activity| {
        let started = env
            .call_method(activity, "startMapPicture", "()V", &[])
            .is_ok();
        if !started {
            // Android refuses a service start from a backgrounded app with an
            // exception; the event loop's thread must not keep it pending.
            let _ = env.exception_clear();
        }
        started
    })
    .unwrap_or(false)
}

/// Display-inset hook for `vera20k::util::display_insets`.
///
/// The activity measures the cutout and the top-left rounded corner from the
/// window insets; the engine moves the message lane and the performance panel in
/// by them.
fn display_insets() -> vera20k::util::display_insets::Insets {
    with_activity(|env, activity| {
        let inset = |env: &mut jni::JNIEnv, name: &str| -> i32 {
            env.call_method(activity, name, "()I", &[])
                .and_then(|value| value.i())
                .unwrap_or(0)
        };
        vera20k::util::display_insets::Insets {
            left: inset(env, "displayInsetLeft"),
            top: inset(env, "displayInsetTop"),
        }
    })
    .unwrap_or_default()
}

/// Calls one of the activity's `method(String...)Z` actions (the Mods page's,
/// and the import's ZIP picker) with `args`; false when it cannot.
fn activity_flag(method: &str, args: &[&str]) -> bool {
    with_activity(|env, activity| {
        let mut strings = Vec::with_capacity(args.len());
        for arg in args {
            strings.push(env.new_string(arg).ok()?);
        }
        let values: Vec<jni::objects::JValue> = strings.iter().map(|text| text.into()).collect();
        let signature = format!("({})Z", "Ljava/lang/String;".repeat(args.len()));
        env.call_method(activity, method, signature, &values)
            .ok()?
            .z()
            .ok()
    })
    .flatten()
    .unwrap_or(false)
}

/// Mods page: export `folder` through the system file manager; the toasts
/// say `done` or `failed`.
fn mod_export(folder: &str, done: &str, failed: &str) -> bool {
    activity_flag("exportMod", &[folder, done, failed])
}

/// Mods page: pack `folder` into a ZIP through the system picker.
fn mod_export_zip(folder: &str, done: &str, failed: &str, progress: &str) -> bool {
    activity_flag("exportModZip", &[folder, done, failed, progress])
}

/// Mods page: pick a mod ZIP in the system file manager; the toast says
/// `failed` when the copy does not work.
fn mod_pick_zip(failed: &str) -> bool {
    activity_flag("pickModZip", &[failed])
}

/// Mods page: pick a mod folder in the system file manager.
fn mod_pick_folder(failed: &str) -> bool {
    activity_flag("pickModFolder", &[failed])
}

/// The mod part a picker copied in, once.
fn mod_take_picked() -> Option<String> {
    with_activity(|env, activity| {
        let value = env
            .call_method(activity, "takePickedModPart", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        env.get_string(&JString::from(value))
            .ok()
            .map(|text| text.to_string_lossy().into_owned())
    })
    .flatten()
    .filter(|part| !part.is_empty())
}

/// Mods page: delete the copies the pickers made.
fn mod_clear_picked() {
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "clearPickedModParts", "()V", &[])
            .is_ok()
    });
}

/// Mods page: forget `folder`'s home-screen shortcuts (`id` and its old name).
fn mod_forget(folder: &str, id: &str) -> bool {
    activity_flag("forgetModShortcut", &[folder, id])
}

/// Mods page: add a home-screen shortcut for `folder` under `id`.
fn mod_pin(folder: &str, id: &str) -> bool {
    activity_flag("pinMod", &[folder, id])
}

/// Resolves a `modid:<id>` entry to its folder by the id file the Mods folder
/// keeps, so a shortcut survives a rename.
fn folder_for_mod_id(data_dir: &std::path::Path, entry: &str) -> Option<String> {
    let id = entry.strip_prefix("modid:")?.trim();
    if id.is_empty() {
        return None;
    }
    let mods = data_dir.join("Mods");
    let entries = std::fs::read_dir(mods).ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(dir.join(".vera20k-mod-id")) else {
            continue;
        };
        if text.trim() == id {
            return entry.file_name().to_str().map(|name| format!("mod:{name}"));
        }
    }
    None
}

/// The entry a launcher shortcut handed over (`VeraActivity.takeLaunchEntry`),
/// read once: `mod:<folder>` picks that mod for this launch.
fn launch_entry() -> Option<String> {
    with_activity(|env, activity| {
        let value = env
            .call_method(activity, "takeLaunchEntry", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        env.get_string(&JString::from(value))
            .ok()
            .map(|text| text.to_string_lossy().into_owned())
    })
    .flatten()
    .filter(|entry| !entry.is_empty())
}

/// The content decoder a launcher handed over (`VeraActivity.takeContentDecoder`,
/// a `content_crypt::Handoff` as bytes), read once; none when the activity has
/// none or no such method.
fn take_content_decoder() -> Option<Vec<u8>> {
    with_activity(|env, activity| {
        let value = match env.call_method(activity, "takeContentDecoder", "()[B", &[]) {
            Ok(value) => value.l().ok()?,
            Err(_) => {
                // An activity of an older launcher has no such method.
                let _ = env.exception_clear();
                return None;
            }
        };
        if value.is_null() {
            return None;
        }
        env.convert_byte_array(jni::objects::JByteArray::from(value)).ok()
    })
    .flatten()
    .filter(|bytes| !bytes.is_empty())
}

/// Installs a handed-over content decoder once at startup; a failure is logged,
/// and an encrypted file then does not open.
fn install_content_decoder_once(bytes: &[u8]) -> Result<(), String> {
    let handoff = vera20k::util::content_crypt::Handoff::read_from(&mut &bytes[..])
        .map_err(|error| format!("content decoder: {error}"))?;
    vera20k::app::content_decoder::install_once(handoff)
}

/// Installs or replaces the content decoder between headless commands.
fn install_content_decoder_replacing(bytes: &[u8]) -> Result<(), String> {
    let handoff = vera20k::util::content_crypt::Handoff::read_from(&mut &bytes[..])
        .map_err(|error| format!("content decoder: {error}"))?;
    vera20k::app::content_decoder::install_replacing(handoff)
}

/// What the launcher that started this activity asked for
/// (`VeraActivity.takeRunDir`).
enum RunRequest {
    /// An ordinary launch: the menu, import, mods.
    None,
    /// Play the match prepared in this directory, as `vera20k -SPAWN` does.
    Dir(std::path::PathBuf),
    /// The launcher asked for a match but the run directory was refused.
    Rejected,
}

/// Parses `VeraActivity.takeRunDir`'s answer: empty, `dir:<path>`, or anything
/// else (`rejected`), which must not fall back to the menu.
fn parse_run_request(text: &str) -> RunRequest {
    if text.is_empty() {
        return RunRequest::None;
    }
    match text.strip_prefix("dir:") {
        Some(dir) if !dir.is_empty() => RunRequest::Dir(std::path::PathBuf::from(dir)),
        _ => RunRequest::Rejected,
    }
}

/// The run directory a launcher handed over, read once.
fn take_run_request() -> RunRequest {
    let text = with_activity(|env, activity| {
        let value = env
            .call_method(activity, "takeRunDir", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        env.get_string(&JString::from(value))
            .ok()
            .map(|text| text.to_string_lossy().into_owned())
    })
    .flatten()
    .unwrap_or_default();
    parse_run_request(&text)
}

/// The exit status of a launch that was refused or could not start; matches
/// `RunDir.REJECTED_EXIT_CODE` in the activity.
const REJECTED_EXIT_CODE: i32 = 2;

/// Ends the launcher-started match's activity with `RESULT_OK` and the exit
/// status (`VeraActivity.finishWithExitCode`). It returns once the activity has
/// posted its result, so the caller can end the process right after.
fn finish_with_exit_code(code: i32) {
    let finished = with_activity(|env, activity| {
        let called = env
            .call_method(
                activity,
                "finishWithExitCode",
                "(I)V",
                &[jni::objects::JValue::Int(code)],
            )
            .is_ok();
        if !called {
            let _ = env.exception_clear();
        }
        called
    })
    .unwrap_or(false);
    if !finished {
        log::warn!("Could not hand exit status {code} to the launcher");
    }
}

/// Enters a launcher's run directory, so `spawn.ini`, `VERA.INI` and the
/// scenario file are read from it and `spawn_result.json` and `except.txt` are
/// written into it, exactly as for a desktop `-SPAWN` launch.
fn enter_run_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::env::set_current_dir(dir)
}

/// Folder-picker hook for `vera20k::util::folder_picker`.
///
/// The picker is the one thing the NDK cannot do itself: a Storage Access
/// Framework tree is readable only through Java's `ContentResolver`, so the
/// activity starts `ACTION_OPEN_DOCUMENT_TREE` and reports back through
/// [`Java_org_vera20k_VeraActivity_nativeOnFolderPicked`].
fn request_folder_picker() -> bool {
    with_activity(|env, activity| {
        env.call_method(activity, "startFolderPicker", "()V", &[])
            .is_ok()
    })
    .unwrap_or(false)
}

/// The import's ZIP route: `ACTION_OPEN_DOCUMENT` reaches every document
/// provider, cloud storage too, where no folder tree can be picked. Its answer
/// arrives through [`Java_org_vera20k_VeraActivity_nativeOnFolderPicked`] too.
fn request_zip_picker() -> bool {
    activity_flag("startZipPicker", &[])
}

fn cancel_import() -> bool {
    with_activity(|env, activity| {
        env.call_method(activity, "cancelImport", "()Z", &[])
            .and_then(|value| value.z())
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Launcher and app-switcher icon hook for `vera20k::util::app_icon`.
///
/// The choice lives in the two activity aliases, which only `PackageManager`
/// can flip; the activity keeps that knowledge in [`VeraActivity.applyAppIcon`].
fn apply_app_icon(vera_icon: bool) {
    let applied = with_activity(|env, activity| {
        env.call_method(
            activity,
            "applyAppIcon",
            "(Z)V",
            &[jni::objects::JValue::Bool(u8::from(vera_icon))],
        )
        .is_ok()
    });
    if applied != Some(true) {
        log::warn!("Could not apply the app icon");
    }
}

/// LAN network hooks for `vera20k::util::lan_network`.
///
/// Android routes a datagram by the process's default network, so the LAN visit
/// runs bound to Wi-Fi while the lobby is open; the activity reports changes
/// back through [`Java_org_vera20k_VeraActivity_nativeOnLanNetworkChanged`].
fn bind_lan_network() {
    let bound = with_activity(|env, activity| {
        env.call_method(activity, "bindLanNetwork", "()V", &[])
            .is_ok()
    });
    if bound != Some(true) {
        log::warn!("Could not bind the LAN visit to the Wi-Fi network");
    }
}

fn release_lan_network() {
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "releaseLanNetwork", "()V", &[])
            .is_ok()
    });
}

/// Default-handle suffix for `vera20k::util::device_identity`.
///
/// A LAN visit drops advertisements whose name matches the local one, and the
/// stock default is `[New Player]` on every install. Android has no text input
/// yet, so the engine appends the activity's Android ID suffix to the default
/// and two fresh installs no longer hide each other's games.
fn handle_suffix() -> Option<String> {
    let suffix = with_activity(|env, activity| {
        let value = env
            .call_method(activity, "defaultHandleSuffix", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        if value.is_null() {
            return None;
        }
        env.get_string(&JString::from(value))
            .ok()
            .map(|text| text.to_string_lossy().into_owned())
    })?;
    suffix.filter(|text| !text.is_empty())
}

/// The activity, kept for the soft-keyboard hooks: [`AndroidApp`] is cheap to
/// clone, and its text-input calls work from any thread.
static ACTIVITY: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// Show the soft keyboard (`util::android_ime`).
fn ime_show() {
    if let Some(app) = ACTIVITY.get() {
        app.show_soft_input(false);
    }
}

/// Hide the soft keyboard.
fn ime_hide() {
    if let Some(app) = ACTIVITY.get() {
        app.hide_soft_input(false);
    }
}

/// What the input method currently holds.
fn ime_state() -> vera20k::util::android_ime::TextState {
    ACTIVITY
        .get()
        .map(|app| {
            let state = app.text_input_state();
            vera20k::util::android_ime::TextState {
                text: state.text,
                cursor: state.selection.start,
                compose: state.compose_region.map(|span| (span.start, span.end)),
            }
        })
        .unwrap_or_default()
}

/// Replace the input method's buffer, with the caret at `cursor` characters.
///
/// The platform counts selection offsets in UTF-16 units while the game counts
/// characters, so a caret after an emoji must be converted before it reaches
/// the platform: `abc👿` is 4 characters but 5 units.
fn ime_set_state(text: &str, cursor: usize) {
    use android_activity::input::{TextInputState, TextSpan};
    if let Some(app) = ACTIVITY.get() {
        let state = vera20k::util::android_ime::TextState::from_edit(text, cursor);
        app.set_text_input_state(TextInputState {
            text: state.text,
            selection: TextSpan {
                start: state.cursor,
                end: state.cursor,
            },
            compose_region: None,
        });
    }
}

/// Tell the input method whether the focused edit hides its text
/// (`app::shell_wol::login::ime_secret`), so its dictionary and suggestions
/// never see a password.
fn ime_set_secret(secret: bool) {
    let _ = with_activity(|env, activity| {
        env.call_method(
            activity,
            "setImeKind",
            "(Z)V",
            &[jni::objects::JValue::Bool(secret as u8)],
        )
        .map(|_| ())
    });
}

/// `VeraHeadless.nativeSetContentDecoder(handoff)`: the content decoder the
/// launcher hands over (a `content_crypt::Handoff` as bytes) for the headless
/// commands this process runs next. Throws a `RuntimeException` when it does
/// not load.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraHeadless_nativeSetContentDecoder<'local>(
    mut env: jni::JNIEnv<'local>,
    _class: jni::objects::JClass<'local>,
    handoff: jni::objects::JByteArray<'local>,
) {
    let result = env
        .convert_byte_array(&handoff)
        .map_err(|error| format!("handoff: {error}"))
        .and_then(|bytes| install_content_decoder_replacing(&bytes));
    if let Err(message) = result {
        let _ = env.throw_new("java/lang/RuntimeException", message);
    }
}

/// `VeraHeadless.nativeRun(args, workDir)`: one of the launcher's headless
/// commands (`--version`, `--probe`, `--generate-map`) for a process that never
/// ran `android_main`. Returns the command's JSON line; on failure throws a
/// `RuntimeException` carrying the message the desktop command prints on stderr.
/// Blocking: the caller keeps it off the UI thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraHeadless_nativeRun<'local>(
    mut env: jni::JNIEnv<'local>,
    _class: jni::objects::JClass<'local>,
    args: jni::objects::JObjectArray<'local>,
    work_dir: JString<'local>,
) -> jstring {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let work_dir: String = env
            .get_string(&work_dir)
            .map_err(|error| format!("workDir: {error}"))?
            .into();
        let count = env
            .get_array_length(&args)
            .map_err(|error| format!("args: {error}"))?;
        let mut list = Vec::with_capacity(count as usize);
        for index in 0..count {
            let item = env
                .get_object_array_element(&args, index)
                .map_err(|error| format!("args[{index}]: {error}"))?;
            let text: String = env
                .get_string(&JString::from(item))
                .map_err(|error| format!("args[{index}]: {error}"))?
                .into();
            list.push(std::ffi::OsString::from(text));
        }
        vera20k::entry::run_headless_android(list, std::path::Path::new(&work_dir))
    }))
    .unwrap_or_else(|panic| {
        let reason = panic
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        Err(format!("the engine panicked: {reason}"))
    });
    match outcome {
        Ok(line) => match env.new_string(line) {
            Ok(text) => text.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Err(message) => {
            // A pending exception (a failed JNI call above) stays; otherwise
            // throw the command's own message.
            if !env.exception_check().unwrap_or(false) {
                let _ = env.throw_new("java/lang/RuntimeException", message);
            }
            std::ptr::null_mut()
        }
    }
}

fn autofill_begin() {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(activity, "jniBeginAutofillFields", "()V", &[])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

fn autofill_add(
    id: i32,
    hint: &str,
    input_type: i32,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    visible: bool,
    text: &str,
) {
    let _ = with_activity(|env, activity| {
        let Ok(hint) = env.new_string(hint) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(text) = env.new_string(text) else {
            let _ = env.exception_clear();
            return;
        };
        if env
            .call_method(
                activity,
                "jniAddAutofillField",
                "(ILjava/lang/String;IIIIIZLjava/lang/String;)V",
                &[
                    jni::objects::JValue::Int(id),
                    (&hint).into(),
                    jni::objects::JValue::Int(input_type),
                    jni::objects::JValue::Int(left),
                    jni::objects::JValue::Int(top),
                    jni::objects::JValue::Int(width),
                    jni::objects::JValue::Int(height),
                    jni::objects::JValue::Bool(visible as u8),
                    (&text).into(),
                ],
            )
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

fn autofill_end(focused: i32) {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(
                activity,
                "jniEndAutofillFields",
                "(I)V",
                &[jni::objects::JValue::Int(focused)],
            )
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

fn autofill_hold() {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(activity, "jniHoldAutofill", "()V", &[])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

fn autofill_commit() {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(activity, "jniCommitAutofill", "()V", &[])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

fn autofill_cancel() {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(activity, "jniCancelAutofill", "()V", &[])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

/// The system filled one atomic Autofill dataset across virtual fields.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeAutofillBatch(
    mut env: jni::JNIEnv,
    _activity: JObject,
    ids: jni::objects::JIntArray,
    texts: jni::objects::JObjectArray,
) {
    if ids.is_null() || texts.is_null() {
        return;
    }
    let Ok(id_len) = env.get_array_length(&ids) else {
        let _ = env.exception_clear();
        return;
    };
    let Ok(text_len) = env.get_array_length(&texts) else {
        let _ = env.exception_clear();
        return;
    };
    let count = id_len.min(text_len).max(0) as usize;
    if count == 0 {
        return;
    }
    let mut id_buf = vec![0i32; count];
    if env.get_int_array_region(&ids, 0, &mut id_buf).is_err() {
        let _ = env.exception_clear();
        return;
    }
    let mut batch = Vec::with_capacity(count);
    for (index, &id) in id_buf.iter().enumerate() {
        let Ok(obj) = env.get_object_array_element(&texts, index as i32) else {
            let _ = env.exception_clear();
            continue;
        };
        if obj.is_null() {
            continue;
        }
        let jstr = JString::from(obj);
        if let Ok(text) = env.get_string(&jstr) {
            batch.push((id, text.to_string_lossy().into_owned()));
        } else {
            let _ = env.exception_clear();
        }
    }
    if !batch.is_empty() {
        vera20k::util::android_autofill::push_batch(batch);
        if let Some(proxy) = POINTER_WAKE.get() {
            let _ = proxy.send_event(());
        }
    }
}

/// Ask the activity for a saved WOL password.
fn wol_credential_request(id: i64) {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(
                activity,
                "requestWolCredential",
                "(J)V",
                &[jni::objects::JValue::Long(id)],
            )
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

/// Cancel any in-flight WOL password request.
fn wol_credential_cancel() {
    let _ = with_activity(|env, activity| {
        if env
            .call_method(activity, "cancelWolCredential", "()V", &[])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

/// Offer a successful WOL sign-in to the system provider.
fn wol_credential_save(name: &str, password: &str) {
    let _ = with_activity(|env, activity| {
        let Ok(name) = env.new_string(name) else {
            let _ = env.exception_clear();
            return;
        };
        let Ok(password) = env.new_string(password) else {
            let _ = env.exception_clear();
            return;
        };
        if env
            .call_method(
                activity,
                "saveWolCredential",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[(&name).into(), (&password).into()],
            )
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
}

/// The activity's answer from the system credential provider.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeWolCredential(
    mut env: jni::JNIEnv,
    _activity: JObject,
    id: jni::sys::jlong,
    name: jni::objects::JString,
    password: jni::objects::JString,
    error: jni::objects::JString,
) {
    let mut text = |value: &jni::objects::JString| {
        if value.is_null() {
            return None;
        }
        match env.get_string(value) {
            Ok(text) => Some(text.to_string_lossy().into_owned()),
            Err(_) => {
                let _ = env.exception_clear();
                None
            }
        }
    };
    let name = text(&name);
    let password = text(&password);
    let error = text(&error);
    vera20k::util::android_credentials::push_result(id, name, password, error);
    if let Some(proxy) = POINTER_WAKE.get() {
        let _ = proxy.send_event(());
    }
}

static POINTER_WAKE: std::sync::OnceLock<winit::event_loop::EventLoopProxy<()>> =
    std::sync::OnceLock::new();

/// One hardware mouse or touchpad event the activity consumed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeMouseEvent(
    _env: jni::JNIEnv,
    _activity: JObject,
    device_id: jni::sys::jint,
    action: jni::sys::jint,
    action_button: jni::sys::jint,
    buttons: jni::sys::jint,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    vscroll: jni::sys::jfloat,
    hscroll: jni::sys::jfloat,
    scroll: jni::sys::jfloat,
    event_time: jni::sys::jlong,
    tool: jni::sys::jint,
    pressure: jni::sys::jfloat,
    tilt: jni::sys::jfloat,
    orientation: jni::sys::jfloat,
    pencil: jni::sys::jboolean,
) {
    let wake = vera20k::app::android_mouse::push(vera20k::app::android_mouse::PointerEvent {
        device_id,
        action,
        action_button,
        buttons,
        x,
        y,
        vscroll,
        hscroll,
        scroll,
        event_time,
        tool,
        pressure,
        tilt,
        orientation,
        pencil: pencil != 0,
    });
    if wake && let Some(proxy) = POINTER_WAKE.get() {
        let _ = proxy.send_event(());
    }
}

/// The OPPO/OnePlus Pencil double-click broadcast.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativePencilAssist(
    _env: jni::JNIEnv,
    _activity: JObject,
    event_time: jni::sys::jlong,
) {
    if vera20k::app::android_stylus::pencil_assist(event_time)
        && let Some(proxy) = POINTER_WAKE.get()
    {
        let _ = proxy.send_event(());
    }
}

/// A heavy stylus press held still for the touch mapper's 400 ms long press.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativePencilHold(
    _env: jni::JNIEnv,
    _activity: JObject,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    event_time: jni::sys::jlong,
) {
    if vera20k::app::android_stylus::pencil_hold(x, y, event_time)
        && let Some(proxy) = POINTER_WAKE.get()
    {
        let _ = proxy.send_event(());
    }
}

/// The activity's BACK press, queued for the game's next frame
/// (`app::input::android_back`). Always true: the activity never finishes the
/// task on BACK.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeBackPressed(
    _env: jni::JNIEnv,
    _activity: JObject,
) -> jni::sys::jboolean {
    let taken = vera20k::app::android_back::press();
    if taken && let Some(proxy) = POINTER_WAKE.get() {
        let _ = proxy.send_event(());
    }
    jni::sys::jboolean::from(taken)
}

/// Whether a match is up: only then does the activity keep the system's edge
/// gestures off the game surface and drop a pointer's BACK.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeInMatch(
    _env: jni::JNIEnv,
    _activity: JObject,
) -> jni::sys::jboolean {
    jni::sys::jboolean::from(vera20k::app::android_back::in_match())
}

/// The activity's import-picker answer: the chosen tree or ZIP as a
/// `content://` URI, or an empty string when the player cancelled.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeOnFolderPicked(
    mut env: jni::JNIEnv,
    activity: JObject,
    picked_uri: JString,
) {
    let picked = env
        .get_string(&picked_uri)
        .ok()
        .map(|text| text.to_string_lossy().into_owned())
        .filter(|text| !text.is_empty());
    match &picked {
        Some(uri) => {
            log::info!("asset import: picked {uri}");
            // The dialog switches to its copying step before the copy's first
            // progress callback can arrive.
            vera20k::util::import_status::note(vera20k::util::import_status::ImportEvent::Started);
            // The copy itself runs on the Java side (only ContentResolver can
            // read a SAF document); this starts it and returns immediately.
            if let Err(error) = env.call_method(
                &activity,
                "startImport",
                "(Ljava/lang/String;)V",
                &[jni::objects::JValue::Object(&picked_uri)],
            ) {
                let _ = env.exception_clear();
                vera20k::util::import_status::note(
                    vera20k::util::import_status::ImportEvent::Failed(format!(
                        "Could not start the copy: {error}"
                    )),
                );
            }
        }
        None => log::info!("asset import: picker cancelled"),
    }
    vera20k::util::folder_picker::deliver(picked);
}

/// The import finished: `ok:<path>` after the copy and VERA.INI are written,
/// `failed:<reason>` otherwise. Runs on the copy's own thread, so it only
/// records the outcome.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeImportFinished(
    mut env: jni::JNIEnv,
    _activity: JObject,
    result: JString,
) {
    let text = env
        .get_string(&result)
        .ok()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    use vera20k::util::import_status::{self, ImportEvent};
    if text == "cancelled" {
        import_status::note(ImportEvent::Cancelled);
    } else if let Some(path) = text.strip_prefix("ok:") {
        log::info!("asset import: copied into {path}; VERA.INI written");
        import_status::note(ImportEvent::Done);
    } else {
        let reason = text.strip_prefix("failed:").unwrap_or(&text).to_owned();
        log::error!("asset import: {reason}");
        import_status::note(ImportEvent::Failed(reason));
    }
    let _ = env.exception_clear();
}

/// Publish only after Java has renamed the complete copy into place. The
/// engine resolves the writable profile and atomically updates its raw bytes,
/// just like the desktop installer.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeSelectImportedGame(
    mut env: jni::JNIEnv,
    _activity: JObject,
    directory: JString,
) {
    let result = (|| -> anyhow::Result<()> {
        let directory: String = env.get_string(&directory)?.into();
        let data = vera20k::util::platform_dir::get()
            .ok_or_else(|| anyhow::anyhow!("The app data directory is unavailable"))?;
        vera20k::util::config::select_game_folder(data, std::path::Path::new(&directory))
    })();
    if let Err(error) = result {
        let _ = env.throw_new("java/io/IOException", error.to_string());
    }
}

/// The import's copy progress, in bytes. Runs on the copy's own thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeImportProgress(
    _env: jni::JNIEnv,
    _activity: JObject,
    copied_bytes: jni::sys::jlong,
) {
    use vera20k::util::import_status::{self, ImportEvent};
    import_status::note(ImportEvent::Progress(copied_bytes.max(0) as u64));
}

/// The activity reports that its Wi-Fi network appeared, left or changed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_VeraActivity_nativeOnLanNetworkChanged(
    _env: jni::JNIEnv,
    _activity: JObject,
) {
    vera20k::util::lan_network::note_changed();
}

/// Bind `nativeOnFolderPicked` to this activity's class.
///
/// Registered from `android_main`, not `JNI_OnLoad`: `FindClass` on the loading
/// thread uses the system class loader and cannot see `org.vera20k.VeraActivity`,
/// so the earlier attempt silently fell through to the symbol lookup that fails
/// on this device (`UnsatisfiedLinkError` for a name `readelf --dyn-syms` shows
/// in the packaged library). Here the activity object is at hand, and the class
/// it reports carries the app's own loader.
///
/// Returns whether the binding took; a caller reports it rather than letting a
/// later crash say so.
fn register_folder_picker_native() -> bool {
    with_activity(|env, activity| {
        let Ok(class) = env.get_object_class(activity) else {
            let _ = env.exception_clear();
            return false;
        };
        let methods = [
            jni::NativeMethod {
                name: "nativeOnFolderPicked".into(),
                sig: "(Ljava/lang/String;)V".into(),
                fn_ptr: Java_org_vera20k_VeraActivity_nativeOnFolderPicked as *mut std::ffi::c_void,
            },
            jni::NativeMethod {
                name: "nativeImportFinished".into(),
                sig: "(Ljava/lang/String;)V".into(),
                fn_ptr: Java_org_vera20k_VeraActivity_nativeImportFinished as *mut std::ffi::c_void,
            },
            jni::NativeMethod {
                name: "nativeImportProgress".into(),
                sig: "(J)V".into(),
                fn_ptr: Java_org_vera20k_VeraActivity_nativeImportProgress as *mut std::ffi::c_void,
            },
            jni::NativeMethod {
                name: "nativeSelectImportedGame".into(),
                sig: "(Ljava/lang/String;)V".into(),
                fn_ptr: Java_org_vera20k_VeraActivity_nativeSelectImportedGame
                    as *mut std::ffi::c_void,
            },
            jni::NativeMethod {
                name: "nativeOnLanNetworkChanged".into(),
                sig: "()V".into(),
                fn_ptr: Java_org_vera20k_VeraActivity_nativeOnLanNetworkChanged
                    as *mut std::ffi::c_void,
            },
        ];
        let registered = env.register_native_methods(class, &methods).is_ok();
        if !registered {
            let _ = env.exception_clear();
        }
        registered
    })
    .unwrap_or(false)
}

/// Ask the system to keep the display on while this window is visible.
///
/// The intro movie runs for minutes with nothing to touch, and Android's own
/// display timeout would otherwise cut it off; no synthetic input event needs
/// to stand in for a tap.
///
/// Only called before the event loop starts, on purpose:
/// `AndroidApp::set_window_flags` takes the activity's lock, and winit holds it
/// for the whole of an event callback, so setting the flag from inside one (say,
/// when a movie begins) deadlocks the loop. The flag lives with the window, so
/// one call at start-up covers every screen until the activity is destroyed.
fn keep_screen_on(app: &AndroidApp) {
    use android_activity::WindowManagerFlags;
    app.set_window_flags(
        WindowManagerFlags::KEEP_SCREEN_ON,
        WindowManagerFlags::empty(),
    );
}

/// Read one entry from the APK's assets through Android's AssetManager.
fn packaged_bytes(app: &AndroidApp, file: &str) -> std::io::Result<Vec<u8>> {
    let name = std::ffi::CString::new(file)?;
    let mut asset = app
        .asset_manager()
        .open(&name)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, file.to_owned()))?;
    Ok(asset.buffer()?.to_vec())
}

fn install_packaged_map(app: &AndroidApp) -> anyhow::Result<()> {
    use vera20k::map::installed::{ARCTIC_MAP, install_arctic_map};

    let maps = vera20k::util::config::GameConfig::load()?
        .paths
        .downloaded_maps_dir();
    install_arctic_map(&maps, || packaged_bytes(app, ARCTIC_MAP))?;
    Ok(())
}

/// Resolved by `android-activity`'s loader trampoline; the name is the ABI.
///
/// Android calls the symbol with the activity's handle, which
/// `android-activity` turns into an `AndroidApp`.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    keep_screen_on(&app);
    vera20k::util::folder_picker::install(vera20k::util::folder_picker::Hooks {
        folder: request_folder_picker,
        zip: request_zip_picker,
        cancel: cancel_import,
    });
    // The screen's rounded corner and cutout hide the top-left of what the game
    // draws there; the activity measures them and the engine moves in by them.
    vera20k::util::display_insets::install(vera20k::util::display_insets::Hooks {
        insets: display_insets,
    });
    // The Mods page cannot hand a path to a file manager on Android: export,
    // Add Mod's pickers and the shortcut pin run in the activity.
    vera20k::util::mod_actions::install(vera20k::util::mod_actions::Hooks {
        export: mod_export,
        export_zip: mod_export_zip,
        pin: mod_pin,
        forget: mod_forget,
        pick_zip: mod_pick_zip,
        pick_folder: mod_pick_folder,
        take_picked: mod_take_picked,
        clear_picked: mod_clear_picked,
    });
    // Android cannot re-execute the game for a hidden map-picture run, so the
    // menus ask the activity to start the `:mappic` helper process instead.
    vera20k::util::mappic::install(vera20k::util::mappic::Hooks {
        start: mappic_start,
    });
    // The launcher icon is a compiled resource, so the VERA Icon box's choice
    // reaches the two activity aliases only through PackageManager.
    vera20k::util::app_icon::install(apply_app_icon);
    // LAN discovery rides the Wi-Fi network: the lobby binds this process to it
    // and the activity reports network changes back through the JNI callback.
    vera20k::util::lan_network::install(vera20k::util::lan_network::Hooks {
        acquire: bind_lan_network,
        release: release_lan_network,
    });
    // The stock LAN default name is the same on every install and two peers left
    // at it never see each other, so the activity supplies an Android ID suffix
    // for the handle until text input lands on this platform.
    vera20k::util::device_identity::install(vera20k::util::device_identity::Hooks {
        handle_suffix,
    });
    // winit's Android backend has no IME text events (winit#4736 adds them), so
    // the engine reads the activity's GameTextInput buffer through these hooks.
    let _ = ACTIVITY.set(app.clone());
    vera20k::util::android_ime::install(vera20k::util::android_ime::Hooks {
        show: ime_show,
        hide: ime_hide,
        state: ime_state,
        set_state: ime_set_state,
        set_secret: ime_set_secret,
    });
    // The WOL account form asks the system password provider for saved
    // credentials; the answer comes back through the JNI callback above.
    vera20k::util::android_credentials::install(vera20k::util::android_credentials::Hooks {
        request: wol_credential_request,
        cancel: wol_credential_cancel,
        save: wol_credential_save,
    });
    // The account form's virtual Autofill nodes live on a transparent View in
    // the activity; this is the field/geometry side of that bridge.
    vera20k::util::android_autofill::install(vera20k::util::android_autofill::Hooks {
        begin: autofill_begin,
        add: autofill_add,
        end: autofill_end,
        hold: autofill_hold,
        commit: autofill_commit,
        cancel: autofill_cancel,
    });
    // Android starts every process in "/" with no writable home. Hand the app's
    // private folder to the engine before anything opens a file: it becomes
    // both the working directory and the settings folder, so logs, VERA.INI, saves and replays all persist there.
    let data_dir = app.internal_data_path();
    match app.internal_data_path() {
        Some(dir) => {
            if let Err(error) = vera20k::entry::adopt_android_data_dir(&dir) {
                eprintln!("cannot use the app data directory: {error:#}");
            }
        }
        None => eprintln!("no internal data path; logs and settings will not persist"),
    }

    let log_path = vera20k::entry::init_logging();
    if vera20k::entry::startup_refused() {
        eprintln!("VERA20k is already running");
        finish_with_exit_code(REJECTED_EXIT_CODE);
        exit_android_process();
    }
    vera20k::entry::log_banner(log_path.as_deref());
    // Before anything reads a mod or a map.
    if let Some(bytes) = take_content_decoder()
        && let Err(error) = install_content_decoder_once(&bytes)
    {
        log::error!("{error}");
    }
    if let Err(error) = install_packaged_map(&app) {
        log::warn!("Could not install the packaged skirmish map: {error:#}");
    }
    if let Some(root) = vera20k::util::platform_dir::get() {
        use vera20k::assets::ice_pack;
        if let Err(error) = ice_pack::install(&root.join(ice_pack::DIRECTORY), |name, _| {
            packaged_bytes(&app, name)
        }) {
            log::warn!("Could not install the packaged ice terrain: {error}");
        }
    }
    // Bind the picker's callback before the player can reach the button, and say
    // whether it took: a silent failure here is what turned a missing folder
    // picker into an `UnsatisfiedLinkError` at the worst moment.
    log::info!(
        "asset import: folder-picker callback registered: {}",
        register_folder_picker_native()
    );

    // A launcher's SPAWN intent, read once. A refused one ends here: the
    // launcher asked for a match, so it gets an answer and no menu.
    let run_dir = match take_run_request() {
        RunRequest::None => None,
        RunRequest::Dir(dir) => Some(dir),
        RunRequest::Rejected => {
            log::error!("the launcher's SPAWN intent named no usable run directory");
            finish_with_exit_code(REJECTED_EXIT_CODE);
            exit_android_process();
        }
    };

    // Android can start a second activity in this same, still-cached process
    // after the player exits to the launcher and taps the icon again. A second
    // winit event loop is impossible (winit keeps process-wide state) and the
    // guard says so, but returning would leave the new activity on its splash
    // for ever. End the process instead, so that tap is a cold start.
    if !claim_event_loop() {
        log::error!("android_main called again; ending this process for a cold relaunch");
        exit_android_process();
    }

    let event_loop: winit::event_loop::EventLoop<()> = match winit::event_loop::EventLoop::builder()
        .with_android_app(app)
        .build()
    {
        Ok(event_loop) => event_loop,
        Err(error) => {
            log::error!("cannot create the Android event loop: {error}");
            return;
        }
    };

    let _ = POINTER_WAKE.set(event_loop.create_proxy());

    if !touch_hud::install() {
        log::warn!("Android touch HUD could not attach; keeping the standard layout");
    }

    // Android has no retail command line. An ordinary launch starts an
    // interactive game; a launcher in the same APK that prepared a run
    // directory asks for a match instead, which goes through the very parser
    // the desktop's `-SPAWN` switch does. Replay and capture launches are
    // desktop automation and stay out of this path.
    let launch_mode = match run_dir.as_deref() {
        None => Ok(vera20k::app::frontend::launch::AppLaunchMode::Interactive(
            vera20k::app::frontend::startup_options::RetailStartupOptions::default(),
        )),
        Some(dir) => {
            log::info!("SPAWN launch in {}", dir.display());
            enter_run_dir(dir)
                .map_err(|error| anyhow::anyhow!("cannot enter {}: {error}", dir.display()))
                .and_then(|()| {
                    vera20k::app::frontend::launch::parse_launch_args([std::ffi::OsString::from(
                        "-SPAWN",
                    )])
                })
        }
    };
    let launch_mode = match launch_mode {
        Ok(mode) => mode,
        Err(error) => {
            log::error!("cannot start the launcher's match: {error:#}");
            finish_with_exit_code(REJECTED_EXIT_CODE);
            exit_android_process();
        }
    };

    // A pinned shortcut can name the mod this launch plays; `VERA.INI` keeps
    // the player's own choice untouched.
    let mut entry = launch_entry();
    if let Some(entry) = entry.as_deref() {
        log::info!("Launch entry: {entry}");
    }
    if let Some(id_entry) = entry.clone().filter(|entry| entry.starts_with("modid:")) {
        match folder_for_mod_id(
            data_dir.as_deref().unwrap_or(std::path::Path::new(".")),
            &id_entry,
        ) {
            Some(folder_entry) => {
                log::info!("Launch entry {id_entry} is {folder_entry}");
                entry = Some(folder_entry);
            }
            None => log::warn!("Launch entry {id_entry} names no mod here"),
        }
    }
    let status = match vera20k::entry::run_with_loop_and_entry(
        launch_mode,
        false,
        event_loop,
        entry.as_deref(),
    ) {
        Ok(0) => 0,
        Ok(status) => {
            log::warn!("VERA20k exited with status {status}");
            status
        }
        Err(error) => {
            log::error!("VERA20k stopped: {error:#}");
            1
        }
    };
    // A launcher-started match reports its status through the activity result;
    // `spawn_result.json` in the run directory says why.
    if run_dir.is_some() {
        finish_with_exit_code(status);
    }
    // One process runs one game. Exiting here (rather than returning and letting
    // Android cache the process) is what makes the launcher's next tap start
    // from a clean slate: the event loop above cannot be rebuilt, so a cached
    // process would serve the new activity nothing but its splash.
    exit_android_process();
}

fn exit_android_process() -> ! {
    log::logger().flush();
    // GameTextInput's process-wide destructor uses the activity thread's
    // JNIEnv. Running it via exit(3) on android_main aborts in CheckJNI.
    // SAFETY: the engine has finished or declined a second event loop. End
    // this process directly so the next launch still gets a fresh loop.
    unsafe { libc::_exit(0) }
}

/// Claims this process's single event loop.
///
/// winit keeps its event loop in a static and panics on a second build, and a
/// panic inside the JNI callback aborts the process with no log line. The first
/// caller wins; every later one is told so the activity can finish quietly.
fn claim_event_loop() -> bool {
    use std::sync::OnceLock;
    static CLAIMED: OnceLock<()> = OnceLock::new();
    CLAIMED.set(()).is_ok()
}

use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn __real_pthread_create(
        thread: *mut *mut c_void,
        attr: *const c_void,
        start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_create(
    thread: *mut *mut c_void,
    attr: *const c_void,
    start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
) -> c_int {
    use std::mem::MaybeUninit;
    let mut attr_copy: MaybeUninit<libc::pthread_attr_t> = MaybeUninit::uninit();
    let mut attr_ptr = attr;

    // SAFETY: `attr` is either null or an initialised `pthread_attr_t` the
    // caller owns, and `attr_copy` is a local of that same type.
    unsafe {
        if !attr.is_null() {
            std::ptr::copy_nonoverlapping(
                attr as *const libc::pthread_attr_t,
                attr_copy.as_mut_ptr(),
                1,
            );
        } else {
            libc::pthread_attr_init(attr_copy.as_mut_ptr());
        }
        attr_ptr = attr_copy.as_ptr() as *const c_void;
        // Keep larger requests and leave caller-provided stacks alone.
        // Bionic can change the recorded size of a caller's stack even
        // though the caller's allocation stays the same size.
        let mut caller_stack: *mut c_void = std::ptr::null_mut();
        let mut caller_len: usize = 0;
        let caller_owns =
            libc::pthread_attr_getstack(attr_copy.as_ptr(), &mut caller_stack, &mut caller_len)
                == 0
                && !caller_stack.is_null();
        let mut size: usize = 0;
        let read = libc::pthread_attr_getstacksize(attr_copy.as_ptr(), &mut size) == 0;
        let requested = if read { size } else { 0 };
        if let Some(wanted) = vera20k::util::thread_stack::android_stack(requested, caller_owns) {
            libc::pthread_attr_setstacksize(attr_copy.as_mut_ptr(), wanted);
            log::info!("android: thread stack {requested} -> {wanted} bytes");
        }
        __real_pthread_create(thread, attr_ptr, start_routine, arg)
    }
}
