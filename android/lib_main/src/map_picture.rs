// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Render one preview in the service process. This entry point never starts
//! GameActivity or shares process state with the running game.

use std::path::Path;

use jni::JNIEnv;
use jni::objects::JObject;
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean};

/// `MapPictureService.nativeRun`: draw the request, then report whether the
/// session finished without a failure.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_vera20k_MapPictureService_nativeRun(
    mut env: JNIEnv,
    service: JObject,
) -> jboolean {
    // The service owns no AndroidApp; hand the context to `ndk_context` so the
    // engine's JNI helpers see the same process state an activity gives them.
    // They run on other threads, which a local reference does not reach.
    if let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(&service)) {
        let context_object = context.as_obj().as_raw();
        // Never deleted: `ndk_context` keeps it for the rest of the process.
        std::mem::forget(context);
        // SAFETY: `vm` is this process's JavaVM and `context_object` a global
        // reference that stays valid for the rest of the process. The service
        // ends its process after this call, so no second call initializes
        // `ndk_context` again.
        unsafe {
            ndk_context::initialize_android_context(
                vm.get_java_vm_pointer().cast(),
                context_object.cast(),
            );
        }
    }
    let Some(files_dir) = files_dir(&mut env, &service) else {
        eprintln!("The map-picture service has no files directory");
        return JNI_FALSE;
    };
    if let Err(error) = vera20k::entry::adopt_android_data_dir(Path::new(&files_dir)) {
        eprintln!("The map-picture service cannot use its folder: {error:#}");
        return JNI_FALSE;
    }
    // Resolve diagnostic mode before the logger records session.json, and
    // install native crash handlers as the main entry does. The helper does
    // not start the watchdog: it never drives the main event loop.
    vera20k::util::diagnostics::configure_from_env_or_cli(false);
    // The map-picture service is a helper of the running game, not a second
    // main game; parallel services are allowed, so it takes no instance lock.
    let mut handlers_installed = false;
    let mut on_session_ready = |path: &Path| {
        vera20k::util::logging::install_panic_hook(Some(path), None);
        vera20k::util::crash::install_native_handlers(false);
        handlers_installed = true;
    };
    match vera20k::util::logging::init_file_logger("map-picture", false, &mut on_session_ready) {
        Ok(path) => {
            eprintln!("Logging to {}", path.display());
            vera20k::entry::log_banner(Some(&path));
        }
        Err(error) => {
            eprintln!("Failed to initialize the map-picture log: {error}");
            let _ = vera20k::util::logging::init_stderr_logger("info");
            if !handlers_installed {
                vera20k::util::logging::install_panic_hook(None, None);
            }
        }
    }
    if !handlers_installed {
        vera20k::util::crash::install_native_handlers(false);
    }
    // The engine's map load needs an 8 MiB stack; the platform's JNI thread is
    // smaller, so the run gets a thread of its own and this call waits for it.
    let outcome = std::thread::Builder::new()
        .name("mappic-run".to_owned())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            std::panic::catch_unwind(vera20k::app::run_map_picture_helper).unwrap_or_else(
                |payload| {
                    let message = payload
                        .downcast_ref::<&str>()
                        .map(|text| (*text).to_owned())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic".to_owned());
                    Err(anyhow::anyhow!("the map-picture run panicked: {message}"))
                },
            )
        })
        .map_err(|error| anyhow::anyhow!("spawn the map-picture run: {error}"))
        .and_then(|worker| {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("the map-picture run panicked"))
        })
        .and_then(|outcome| outcome);
    let ok = match outcome {
        Ok(()) => {
            log::info!("The map-picture helper finished");
            true
        }
        Err(error) => {
            log::error!("The map-picture helper stopped: {error:#}");
            false
        }
    };
    log::logger().flush();
    // Panics are recorded by the hook and caught above; reaching here is an
    // ordinary service completion, not an unclean process exit.
    vera20k::util::crash::mark_run_clean();
    if ok { JNI_TRUE } else { JNI_FALSE }
}

/// The service's private folder, through `Context.getFilesDir()`.
fn files_dir(env: &mut JNIEnv, service: &JObject) -> Option<String> {
    let file = env
        .call_method(service, "getFilesDir", "()Ljava/io/File;", &[])
        .ok()?
        .l()
        .ok()?;
    let path = env
        .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .ok()?
        .l()
        .ok()?;
    env.get_string(&jni::objects::JString::from(path))
        .ok()
        .map(Into::into)
}
