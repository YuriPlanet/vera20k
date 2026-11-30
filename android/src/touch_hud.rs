use jni::objects::{JObject, JString};
use jni::sys::{jintArray, jstring};
use jni::{JNIEnv, NativeMethod};
use vera20k::touch_hud::{self, Picture};

pub(crate) fn install() -> bool {
    super::with_activity(|env, activity| {
        let registered = env.get_object_class(activity).and_then(|class| {
            env.register_native_methods(
                class,
                &[
                    method("nativeHudReady", "()V", ready as *mut _),
                    method(
                        "nativeHudState",
                        "()Ljava/lang/String;",
                        state as *mut _,
                    ),
                    method(
                        "nativeHudCommand",
                        "(Ljava/lang/String;)V",
                        command as *mut _,
                    ),
                    method(
                        "nativeHudPicture",
                        "(Ljava/lang/String;)[I",
                        picture as *mut _,
                    ),
                ],
            )
        });
        let installed = registered
            .and_then(|()| env.call_method(activity, "installTouchHud", "()V", &[]))
            .is_ok();
        if !installed {
            let _ = env.exception_clear();
        }
        installed
    })
    .unwrap_or(false)
}

fn method(name: &str, sig: &str, fn_ptr: *mut std::ffi::c_void) -> NativeMethod {
    NativeMethod { name: name.into(), sig: sig.into(), fn_ptr }
}

extern "system" fn ready(_env: JNIEnv, _activity: JObject) {
    touch_hud::set_active(true);
}

extern "system" fn state(env: JNIEnv, _activity: JObject) -> jstring {
    env.new_string(touch_hud::state())
        .map(JString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

extern "system" fn command(mut env: JNIEnv, _activity: JObject, json: JString) {
    let Ok(json) = env.get_string(&json) else { return };
    if touch_hud::queue(json.into())
        && let Some(proxy) = super::POINTER_WAKE.get()
    {
        let _ = proxy.send_event(());
    }
}

extern "system" fn picture(mut env: JNIEnv, _activity: JObject, id: JString) -> jintArray {
    let Ok(id) = env.get_string(&id) else { return std::ptr::null_mut() };
    let id = String::from(id);
    let pixels = match touch_hud::picture(id, |width, height, rgba| {
        let mut data = Vec::with_capacity(2 + rgba.len() / 4);
        data.extend([width as i32, height as i32]);
        data.extend(
            rgba.chunks_exact(4)
                .map(|p| i32::from_be_bytes([p[3], p[0], p[1], p[2]])),
        );
        data
    }) {
        Picture::Pending => return std::ptr::null_mut(),
        Picture::Missing => Vec::new(),
        Picture::Ready(pixels) => pixels,
    };
    let Ok(array) = env.new_int_array(pixels.len() as i32) else {
        return std::ptr::null_mut();
    };
    if env.set_int_array_region(&array, 0, &pixels).is_err() {
        return std::ptr::null_mut();
    }
    array.into_raw()
}
