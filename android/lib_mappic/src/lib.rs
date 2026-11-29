//! The Android map-picture helper, a second library loaded in its own process.
//!
//! The menus cannot start the game's `--map-picture` run by re-executing the
//! binary: on Android that is `app_process64`, and a bare app_process cannot
//! load the game. This library is the hidden run's home instead: the `:mappic`
//! process loads it, reads the request the menus wrote, and draws one picture
//! into the same `MapPreviews` folder the menus read.
//!
//! The process runs one picture and exits. Loading a map changes process-wide
//! tables a live game must not see, which is why this is a process of its own.

#![cfg(target_os = "android")]

use android_activity::AndroidApp;
use std::path::Path;
use winit::platform::android::EventLoopBuilderExtAndroid;

use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn __real_pthread_create(
        thread: *mut *mut c_void,
        attr: *const c_void,
        start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
}

/// The game's threads need an 8 MiB stack (the loader's starts at 2 MiB); the
/// helper links the same `pthread_create` wrap the app library does.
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
        let mut caller_stack: *mut c_void = std::ptr::null_mut();
        let mut caller_len: usize = 0;
        let caller_owns = libc::pthread_attr_getstack(
            attr_copy.as_ptr(),
            &mut caller_stack,
            &mut caller_len,
        ) == 0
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

/// Where the menus leave the request, relative to the app's folder, which is
/// both processes' working directory (`VeraActivity`'s start-up sets it).
const REQUEST: &str = "tmp/mappic-request";

/// Resolved by `android-activity`'s loader trampoline; the name is the ABI.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    // The app's private folder is the working directory and the settings
    // folder for this process too; the engine refuses to start without it.
    if let Some(dir) = app.internal_data_path() {
        if let Err(error) = vera20k::entry::adopt_android_data_dir(&dir) {
            eprintln!("cannot use the app data directory: {error:#}");
        }
    }
    // A log of its own: the menus' ra2.log stays readable while a helper runs.
    let log_path = match vera20k::util::logging::init_file_logger("map-picture") {
        Ok(path) => {
            eprintln!("Logging to {}", path.display());
            Some(path)
        }
        Err(error) => {
            eprintln!("Failed to initialize the map-picture log: {error}");
            let _ = vera20k::util::logging::init_stderr_logger("info");
            None
        }
    };
    vera20k::entry::log_banner(log_path.as_deref());
    let request = match vera20k::app::map_picture::MapPictureRequest::read_request_file(
        Path::new(REQUEST),
    ) {
        Ok(request) => request,
        Err(error) => {
            log::error!("The map-picture helper has no request: {error:#}");
            log::logger().flush();
            std::process::exit(2);
        }
    };
    log::info!("The map-picture helper draws {}", request.map());
    let event_loop = match winit::event_loop::EventLoop::builder()
        .with_android_app(app)
        .build()
    {
        Ok(event_loop) => event_loop,
        Err(error) => {
            log::error!("The map-picture helper has no event loop: {error:#}");
            log::logger().flush();
            std::process::exit(3);
        }
    };
    let status = vera20k::entry::run_map_picture(request, event_loop);
    match status {
        Ok(0) => log::info!("The map-picture helper finished"),
        Ok(code) => log::warn!("The map-picture helper exited with {code}"),
        Err(error) => log::error!("The map-picture helper stopped: {error:#}"),
    }
    log::logger().flush();
    // One process, one picture: the menus start a fresh one for the next map.
    // `_exit` skips bionic's process-wide destructors, whose DeletedGlobalRef
    // runs on the wrong thread here and aborts (issue #5225's exit path).
    unsafe { libc::_exit(0) };
}
