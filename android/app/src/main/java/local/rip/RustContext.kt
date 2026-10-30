package local.rip

import android.content.Context

/** Hands the ripper the app's Java VM and context, which it opens audio inputs through. */
object RustContext {
    private var initialised = false

    fun init(context: Context) {
        if (initialised) return
        System.loadLibrary("rip_ffi")
        init(context.applicationContext as Any)
        initialised = true
    }

    @JvmStatic
    private external fun init(context: Any)
}
