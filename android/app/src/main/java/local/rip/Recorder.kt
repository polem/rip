package local.rip

import android.content.Context
import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.rip_ffi.Import
import uniffi.rip_ffi.Input
import uniffi.rip_ffi.Status
import uniffi.rip_ffi.StopReason
import uniffi.rip_ffi.defaultPair
import uniffi.rip_ffi.inputPairs
import uniffi.rip_ffi.phonoInput

/** The one recording, past the record screen: the user may go anywhere in the app while a side records. */
class Recorder(private val context: Context, private val library: Library) {
    private val scope = MainScope()
    // The input last chosen, by its name, opened again when present; each interface's pair last recorded, those chosen
    // under the Audio 6's former names dropped.
    private val inputChoice = context.getSharedPreferences("input", Context.MODE_PRIVATE)
    private val pairChoices = context.getSharedPreferences("inputPairs", Context.MODE_PRIVATE)
    /** The album whose input is open, or which a stop is saving. */
    var album by mutableStateOf<String?>(null)
        private set
    var input by mutableStateOf<Input?>(null)
        private set
    var pair by mutableIntStateOf(0)
        private set
    var recording by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var status by mutableStateOf<Status?>(null)
        private set
    /** The side being recorded, and its peaks as of `drawn` frames. */
    var side by mutableIntStateOf(0)
        private set
    var peaks by mutableStateOf(emptyList<Float>())
        private set
    var drawn by mutableStateOf(0uL)
        private set
    /** The input is open only to be listened to and metered: [begin] starts its take. */
    var listening by mutableStateOf(false)
        private set
    /** Told the album whose side stopped. */
    var stopped: ((String) -> Unit)? = null
    /** The audio file being imported as the side, instead of the input. */
    var importing by mutableStateOf<Import?>(null)
        private set
    /** The picked file, read through until its import stops. */
    private var file: ParcelFileDescriptor? = null

    /** The share of the file imported so far, when its length is known. */
    val imported: Float?
        get() = importing?.frames?.takeIf { it > 0uL }?.let { frames -> status?.let { minOf(it.frames.toFloat() / frames.toFloat(), 1f) } }

    /** Nothing is taken yet. */
    val armed get() = recording && status?.armed == true
    /** A side is being taken. */
    val capturing get() = recording && !armed

    /** The names the user gave each interface's pairs, by the interface's name and the pair. */
    private val pairNames = context.getSharedPreferences("pairNames", Context.MODE_PRIVATE)
    /** The names of the chosen input's pairs. */
    var pairs by mutableStateOf(emptyList<String>())
        private set

    private fun pairNameKey(input: Input, pair: Int) = "${input.name}.$pair"

    // Android gives no names to an input's channels.
    private fun pairsOf(chosen: Input?) = chosen?.let { input ->
        val renamed = (0 until maxOf(input.channels.toInt(), 1)).mapNotNull { p ->
            pairNames.getString(pairNameKey(input, p), null)?.let { p.toUShort() to it }
        }.toMap()
        inputPairs(input.name, input.channels, emptyList(), renamed)
    } ?: emptyList()

    private fun pairOf(chosen: Input?) =
        chosen?.let { pairChoices.getInt(it.name, defaultPair(it.name).toInt()).coerceAtMost(pairs.size - 1) } ?: 0

    /** The inputs present, the one last chosen selected again unless a recording holds one. */
    fun inputs(): List<Input> = (library.run { library.ripper.inputs() } ?: emptyList()).also { inputs ->
        if (album != null) return@also
        input = inputs.firstOrNull { it.name == inputChoice.getString("name", null) }
        pairs = pairsOf(input)
        pair = pairOf(input)
    }

    fun choose(chosen: Input?) {
        input = chosen
        pairs = pairsOf(chosen)
        pair = pairOf(chosen)
        inputChoice.edit().putString("name", chosen?.name).apply()
    }

    fun renamed(pair: Int) = input?.let { pairNames.contains(pairNameKey(it, pair)) } == true

    /** Names the chosen input's pair [pair], back to its own name when null. */
    fun rename(pair: Int, name: String?) {
        val key = pairNameKey(input ?: return, pair)
        pairNames.edit().apply { if (name == null) remove(key) else putString(key, name) }.apply()
        pairs = pairsOf(input)
    }

    fun choosePair(index: Int) {
        pair = index
        pairChoices.edit().putInt(input!!.name, index).apply()
    }

    fun start(id: String, listen: Boolean) {
        album = id
        busy = true
        side = library.album(id)?.sides?.size ?: 0
        peaks = emptyList()
        drawn = 0uL
        RecordingService.start(context)
        scope.launch {
            recording = library.background {
                input?.let { input -> phonoInput(input.name, pair.toUShort())?.let { Traktor.setPhono(context, pair) } }
                if (listen) it.listen(id, input?.id, pair.toUShort()) else it.start(id, input?.id, pair.toUShort())
            } != null
            listening = recording && listen
            busy = false
            if (recording) poll(id) else close()
        }
    }

    /**
     * Imports the audio file [uri] as the next side of [id], as a recorded one. Read by its descriptor's path: a picked
     * document's provider gives no file path.
     */
    fun importSide(id: String, uri: Uri) {
        if (album != null) return
        album = id
        busy = true
        side = library.album(id)?.sides?.size ?: 0
        peaks = emptyList()
        drawn = 0uL
        scope.launch {
            importing = library.background {
                val opened = context.contentResolver.openFileDescriptor(uri, "r")!!.also { file = it }
                it.importSide(id, "/proc/self/fd/${opened.fd}")
            }
            if (importing?.lossy == true) library.notice = "This file is MP3 or AAC: the side is not lossless"
            recording = importing != null
            busy = false
            if (recording) poll(id) else close()
        }
    }

    private fun poll(id: String) = scope.launch {
        while (recording) {
            val s = library.ripper.status()
            status = s
            if (!s.armed && s.frames >= drawn + s.rate) {
                library.background { it.overview(id, side.toUInt(), 0uL, s.frames, 300u) }?.let { peaks = it }
                drawn = s.frames
            }
            if (!s.recording) stop(s.stopReason)
            delay(50)
        }
    }

    /** Starts the take of an input opened to listen or armed. */
    fun begin() {
        library.ripper.begin()
        listening = false
    }

    /** Ends the side; a cancelled import's is deleted. */
    fun stop(reason: StopReason? = null, cancel: Boolean = false) {
        val id = album ?: return
        val side = side.toUInt()
        recording = false
        busy = true
        scope.launch {
            library.changeInBackground {
                val stopped = it.stop()
                if (cancel) it.deleteSide(id, side) else stopped
            }
            close()
            // The new side is then named and cut after the sleeve's tracklist.
            if (library.album(id)?.photos?.any { it.lines.isNotEmpty() } == true) library.readSleeve(id)
            when (reason) {
                StopReason.SILENCE -> library.notice = "Stopped after ${library.stopAfterSilence} s of silence"
                StopReason.LOCKED_GROOVE -> library.notice = "Stopped at the run-out groove"
                StopReason.UNPLUGGED -> library.notice = "Stopped: the input was unplugged"
                StopReason.END_OF_FILE, null -> {}
            }
            stopped?.invoke(id)
        }
    }

    /** Closes the input of an armed recording, which made no side. */
    fun disarm(then: () -> Unit = {}) {
        recording = false
        busy = true
        scope.launch {
            library.background { it.disarm() }
            close()
            then()
        }
    }

    private fun close() {
        RecordingService.stop(context)
        file?.close()
        file = null
        importing = null
        album = null
        listening = false
        status = null
        busy = false
    }
}
