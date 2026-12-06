// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The Android map-picture helper, a second library loaded in its own process.
//!
//! The menus cannot start the game's `--map-picture` run by re-executing the
//! binary: on Android that is `app_process64`, and a bare app_process cannot
//! load the game. This library is the hidden run's home instead: the `:mappic`
//! process loads it, reads the request the menus wrote, and draws one picture
//! into the same `MapPreviews` folder the menus read.
//!
//! It is hosted by a service, not an activity. Starting an activity would pause
//! the game's own and winit drops its surface and audio; with none, the picture
//! renders offscreen and the menus keep running.

#![cfg(target_os = "android")]

use std::path::Path;

use jni::JNIEnv;
use jni::objects::JObject;
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean};

unsafe extern "C" {
    fn __real_pthread_create(
        thread: *mut *mut std::ffi::c_void,
        attr: *const std::ffi::c_void,
        start_routine: extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void,
        arg: *mut std::ffi::c_void,
    ) -> std::ffi::c_int;
}

/// The threads this library starts get the game's 8 MiB stack, the same
/// `--wrap=pthread_create` the app library installs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_create(
    thread: *mut *mut std::ffi::c_void,
    attr: *const std::ffi::c_void,
    start_routine: extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void,
    arg: *mut std::ffi::c_void,
) -> std::ffi::c_int {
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
        attr_ptr = attr_copy.as_ptr() as *const std::ffi::c_void;
        let mut caller_stack: *mut std::ffi::c_void = std::ptr::null_mut();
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

/// Satisfies the Android game-activity glue the client's winit feature links
/// into every library that depends on it. This library is hosted by a service
/// and never starts an activity, so nothing calls this.
#[unsafe(no_mangle)]
pub extern "C" fn android_main(_app: *mut std::ffi::c_void) {}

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
    match vera20k::util::logging::init_file_logger("map-picture") {
        Ok(path) => {
            eprintln!("Logging to {}", path.display());
            vera20k::util::logging::install_panic_hook(Some(&path), None);
            vera20k::entry::log_banner(Some(&path));
        }
        Err(error) => {
            eprintln!("Failed to initialize the map-picture log: {error}");
            let _ = vera20k::util::logging::init_stderr_logger("info");
            vera20k::util::logging::install_panic_hook(None, None);
        }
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
