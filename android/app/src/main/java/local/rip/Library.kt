package local.rip

import android.content.ContentValues
import android.content.Context
import android.os.Environment
import android.provider.MediaStore
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Ripper

/** The albums, kept in step with the ripper's: every change is saved at once. */
class Library(private val context: Context) {
    private val music = File(context.filesDir, "Music")
    val ripper = Ripper(File(context.filesDir, "Takes").path, music.path)
    var albums by mutableStateOf(run { ripper.albums() } ?: emptyList())
        private set
    var error by mutableStateOf<String?>(null)

    fun album(id: String) = albums.firstOrNull { it.id == id }

    fun create(): Album? = run { ripper.createAlbum().also { albums = listOf(it) + albums } }

    fun save(album: Album) = run {
        ripper.saveAlbum(album)
        replace(album)
    }

    fun delete(album: Album) = run {
        ripper.deleteAlbum(album.id)
        albums = albums.filter { it.id != album.id }
    }

    /** Runs a ripper call that returns the album it changed. */
    fun change(body: (Ripper) -> Album) = run { replace(body(ripper)) }

    private fun replace(album: Album) {
        albums = albums.map { if (it.id == album.id) album else it }
    }

    fun <T> run(body: () -> T): T? = try {
        body()
    } catch (e: Exception) {
        error = e.message ?: e.toString()
        null
    }

    /**
     * Encodes the album's tracks, then files them into the shared Music folder under `Rip/`, where other apps
     * find them: the app's own files are out of their reach. Blocks: call it off the main thread.
     */
    fun export(id: String): Int {
        val resolver = context.contentResolver
        val collection = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val paths = ripper.export(id)
        for (path in paths) {
            val file = File(music, path)
            val folder = "${Environment.DIRECTORY_MUSIC}/Rip/${File(path).parent}/"
            // An export done again replaces the tracks this app filed before.
            resolver.delete(
                collection,
                "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
                arrayOf(folder, file.name),
            )
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
                put(MediaStore.MediaColumns.MIME_TYPE, "audio/flac")
                put(MediaStore.MediaColumns.RELATIVE_PATH, folder)
            }
            val uri = resolver.insert(collection, values) ?: error("MediaStore refused ${file.name}")
            resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
            file.delete()
        }
        return paths.size
    }
}

fun duration(frames: ULong, rate: UInt): String {
    val seconds = (frames / maxOf(rate, 1u).toULong()).toLong()
    return "%d:%02d".format(seconds / 60, seconds % 60)
}
