//! Hands cpal the app's Java VM and context: on Android it lists and opens audio
//! devices through Java, and only an app's own code can reach them.

use anyhow::anyhow;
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

/// Sets a Traktor Audio 6's input pair `pair`, A or B, to phono, by the vendor request Linux's snd-usb-audio sends
/// it (sound/usb/mixer_quirks.c), on the device file of the app's `UsbDeviceConnection`, which keeps it. Sent to the
/// device, not an interface: none is taken from the system's audio.
#[uniffi::export]
pub fn set_traktor_phono(fd: i32, pair: u16) -> crate::Result<()> {
    #[repr(C)]
    struct CtrlTransfer {
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        length: u16,
        timeout: u32,
        data: *mut std::ffi::c_void,
    }
    /// `USBDEVFS_CONTROL`: `_IOWR('U', 0, struct usbdevfs_ctrltransfer)`.
    const CONTROL: libc::Ioctl =
        ((3 << 30) | (size_of::<CtrlTransfer>() << 16) | ((b'U' as usize) << 8)) as libc::Ioctl;
    const PHONO: u8 = 0x02;
    // The request's index is the input's first channel: A is on 3–4, B on 5–6.
    let index = match pair {
        1 => 0x03,
        2 => 0x05,
        _ => Err(anyhow!("only inputs A and B have a phono preamp"))?,
    };
    let mut transfer = CtrlTransfer {
        request_type: 0x40,
        request: PHONO,
        value: 1,
        index,
        length: 0,
        timeout: 1000,
        data: std::ptr::null_mut(),
    };
    if unsafe { libc::ioctl(fd, CONTROL, &raw mut transfer) } < 0 {
        Err(anyhow::Error::from(std::io::Error::last_os_error()))?;
    }
    Ok(())
}
