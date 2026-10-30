package local.rip

import android.content.Context

/** Hands the ripper the app's Java VM and context, which it opens audio inputs through. */
object RustContext {
    fun init(context: Context) {
        System.loadLibrary("rip_ffi")
        initContext(context.applicationContext)
    }

    @JvmStatic
    private external fun initContext(context: Any)
}
