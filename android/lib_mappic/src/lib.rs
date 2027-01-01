// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Compatibility library for shells that still load `vera20k_mappic`.
//! Current shells load the game library in both processes.

#![cfg(target_os = "android")]

#[path = "../../lib_main/src/map_picture.rs"]
mod map_picture;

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
