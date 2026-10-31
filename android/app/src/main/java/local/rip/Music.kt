package local.rip

import android.content.ContentUris
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.documentfile.provider.DocumentFile
import java.io.ByteArrayOutputStream

class Song(val uri: Uri, val file: String, val title: String, val artist: String, val disc: Int, val number: Int?, val duration: Long)

class MusicAlbum(val title: String, val artist: String, val year: String?, val cover: ByteArray?, val songs: List<Song>)

/** The exported albums, read back from where exports go: their folders, tags and covers. */
class Music(private val context: Context, private val library: Library) {
    var albums by mutableStateOf(emptyList<MusicAlbum>())
        private set

    suspend fun refresh() {
        library.background { scan() }?.let { albums = it }
    }

    private fun scan(): List<MusicAlbum> {
        val files = library.exports?.let { DocumentFile.fromTreeUri(context, it) }?.let(::walk) ?: exportedToMusic()
        return files.groupBy { it.folder }.values.map(::album).sortedWith(compareBy({ it.artist.lowercase() }, { it.title.lowercase() }))
    }

    private class Exported(val folder: String, val uri: Uri, val name: String)

    private fun walk(folder: DocumentFile): List<Exported> = folder.listFiles().flatMap { file ->
        if (file.isDirectory) walk(file)
        else listOfNotNull(file.name?.takeIf { it.endsWith(".flac") || it.endsWith(".m4a") }?.let { Exported(folder.uri.toString(), file.uri, it) })
    }

    /** Only the files this app filed are listed without a permission: those are its exports. */
    private fun exportedToMusic(): List<Exported> {
        val collection = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val columns = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.RELATIVE_PATH)
        val files = mutableListOf<Exported>()
        context.contentResolver.query(collection, columns, "${MediaStore.MediaColumns.RELATIVE_PATH} LIKE ?", arrayOf("Music/Rip/%"), null)?.use {
            while (it.moveToNext()) files += Exported(it.getString(2), ContentUris.withAppendedId(collection, it.getLong(0)), it.getString(1))
        }
        return files
    }

    private fun album(files: List<Exported>): MusicAlbum {
        var album = ""
        var artist = ""
        var year: String? = null
        val songs = files.map { file ->
            MediaMetadataRetriever().use { tags ->
                tags.setDataSource(context, file.uri)
                fun tag(key: Int) = tags.extractMetadata(key)?.takeIf { it.isNotBlank() }
                album = tag(MediaMetadataRetriever.METADATA_KEY_ALBUM) ?: album
                artist = tag(MediaMetadataRetriever.METADATA_KEY_ALBUMARTIST) ?: tag(MediaMetadataRetriever.METADATA_KEY_ARTIST) ?: artist
                // FLAC files carry it as DATE, which Android reads into DATE rather than YEAR.
                year = tag(MediaMetadataRetriever.METADATA_KEY_YEAR) ?: tag(MediaMetadataRetriever.METADATA_KEY_DATE)?.take(4) ?: year
                Song(
                    file.uri,
                    file.name,
                    tag(MediaMetadataRetriever.METADATA_KEY_TITLE) ?: file.name.substringAfter(" - ").substringBeforeLast('.'),
                    tag(MediaMetadataRetriever.METADATA_KEY_ARTIST) ?: artist,
                    tag(MediaMetadataRetriever.METADATA_KEY_DISC_NUMBER)?.substringBefore('/')?.toIntOrNull() ?: 1,
                    tag(MediaMetadataRetriever.METADATA_KEY_CD_TRACK_NUMBER)?.substringBefore('/')?.toIntOrNull(),
                    tag(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0,
                )
            }
        }.sortedWith(compareBy({ it.disc }, { it.number }, { it.file }))
        val cover = MediaMetadataRetriever().use { tags ->
            tags.setDataSource(context, songs.first().uri)
            tags.embeddedPicture?.let(::shrink)
        }
        return MusicAlbum(album, artist, year, cover, songs)
    }

    /** Covers go into every queued track and through the media session: a few hundred pixels are enough. */
    private fun shrink(picture: ByteArray): ByteArray {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(picture, 0, picture.size, bounds)
        val options = BitmapFactory.Options().apply { inSampleSize = maxOf(1, minOf(bounds.outWidth, bounds.outHeight) / 600) }
        val bitmap = BitmapFactory.decodeByteArray(picture, 0, picture.size, options)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray()
    }
}
