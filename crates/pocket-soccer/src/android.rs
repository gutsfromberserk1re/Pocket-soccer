// The few Android system calls winit does not cover.
use jni::{objects::{JObject, JValue}, sys::jobject, JNIEnv, JavaVM};
use std::{ffi::c_void, sync::OnceLock};

static APP: OnceLock<(usize, usize)> = OnceLock::new();

pub fn init(vm: *mut c_void, activity: *mut c_void) {
    let _ = APP.set((vm as usize, activity as usize));
    // Without a multicast lock many phones drop the LAN discovery broadcasts.
    with_activity(|env, activity| {
        let service = env.new_string("wifi")?;
        let wifi = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)])?.l()?;
        let tag = env.new_string("pocketsoccer")?;
        let lock = env.call_method(&wifi, "createMulticastLock", "(Ljava/lang/String;)Landroid/net/wifi/WifiManager$MulticastLock;", &[JValue::Object(&tag)])?.l()?;
        env.call_method(&lock, "acquire", "()V", &[])?;
        // Keep the lock alive for the life of the app.
        std::mem::forget(env.new_global_ref(&lock)?);
        Ok(())
    });
}

pub fn keyboard(show: bool) {
    with_activity(|env, activity| {
        let service = env.new_string("input_method")?;
        let imm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)])?.l()?;
        if show {
            env.call_method(&imm, "toggleSoftInput", "(II)V", &[JValue::Int(2), JValue::Int(0)])?;
        } else {
            let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
            let view = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
            let token = env.call_method(&view, "getWindowToken", "()Landroid/os/IBinder;", &[])?.l()?;
            env.call_method(&imm, "hideSoftInputFromWindow", "(Landroid/os/IBinder;I)Z", &[JValue::Object(&token), JValue::Int(0)])?;
        }
        Ok(())
    });
}

fn with_activity(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<()>) {
    let Some(&(vm, activity)) = APP.get() else { return };
    // SAFETY: both pointers come from android-activity and stay valid while the app runs.
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm as *mut _) }) else { return };
    let Ok(mut env) = vm.attach_current_thread() else { return };
    let activity = unsafe { JObject::from_raw(activity as jobject) };
    if f(&mut env, &activity).is_err() { let _ = env.exception_clear(); }
}
