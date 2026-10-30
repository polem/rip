//! Hands cpal the app's Java VM and context: on Android it lists and opens audio
//! devices through Java, and only an app's own code can reach them.

use jni_sys::{JNIEnv, JavaVM, jclass, jobject};

/// `RustContext.initContext(context)`, called once before the ripper is made.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_local_rip_RustContext_initContext(
    env: *mut JNIEnv,
    _class: jclass,
    context: jobject,
) {
    unsafe {
        let functions = &**env;
        let mut vm: *mut JavaVM = std::ptr::null_mut();
        (functions.v1_2.GetJavaVM)(env, &mut vm);
        let context = (functions.v1_2.NewGlobalRef)(env, context);
        ndk_context::initialize_android_context(vm.cast(), context.cast());
    }
}
