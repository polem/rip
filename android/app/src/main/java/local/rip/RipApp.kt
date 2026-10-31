package local.rip

import android.app.Application

/** Holds the one library: activities come and go (a rotation), a recording goes on. */
class RipApp : Application() {
    val library by lazy {
        RustContext.init(this)
        Library(this)
    }
    val music by lazy { Music(this, library) }
    val playback by lazy { Playback(this) }
}
