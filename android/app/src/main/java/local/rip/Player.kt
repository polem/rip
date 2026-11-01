package local.rip

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.ShuffleOrder
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionToken
import uniffi.rip_ffi.Ripper
import uniffi.rip_ffi.TrackWav

/** Plays the music library on, with its notification, the lock screen's and the headset's controls. */
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val music = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()
        // Audio focus leaves recording alone: neither the input nor the monitor holds any.
        val takes = DefaultMediaSourceFactory(TakeSource.Factory((application as RipApp).library.ripper, DefaultDataSource.Factory(this)))
        val player = ExoPlayer.Builder(this).setMediaSourceFactory(takes).setAudioAttributes(music, true).setHandleAudioBecomingNoisy(true).build()
            .apply { setShuffleOrder(Following(IntArray(0))) }
        session = MediaSession.Builder(this, player)
            .setSessionActivity(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        session?.run {
            player.release()
            release()
        }
        super.onDestroy()
    }
}

/** A record's track from its take through the record's sound, as the WAV file the ripper streams; any other file from [files]. */
private class TakeSource(private val ripper: Ripper, private val files: DataSource) : DataSource by files {
    class Factory(private val ripper: Ripper, private val files: DataSource.Factory) : DataSource.Factory {
        override fun createDataSource() = TakeSource(ripper, files.createDataSource())
    }

    private var wav: TrackWav? = null
    private var uri: Uri? = null
    private var bytes = ByteArray(0)
    private var at = 0
    private var left = 0L

    override fun open(dataSpec: DataSpec): Long {
        if (dataSpec.uri.scheme != TAKE_SCHEME) return files.open(dataSpec)
        val (album, side, track) = dataSpec.uri.pathSegments
        val wav = ripper.trackWav(album, side.toUInt(), track.toUInt(), dataSpec.position.toULong()).also { this.wav = it }
        uri = dataSpec.uri
        left = if (dataSpec.length != C.LENGTH_UNSET.toLong()) dataSpec.length else wav.length().toLong() - dataSpec.position
        return left
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        val wav = wav ?: return files.read(buffer, offset, length)
        if (left == 0L) return C.RESULT_END_OF_INPUT
        if (at == bytes.size) {
            bytes = wav.read()
            at = 0
            if (bytes.isEmpty()) return C.RESULT_END_OF_INPUT
        }
        val count = minOf(length.toLong(), (bytes.size - at).toLong(), left).toInt()
        bytes.copyInto(buffer, offset, at, at + count)
        at += count
        left -= count
        return count
    }

    override fun getUri() = uri ?: files.uri

    override fun close() {
        val wav = wav ?: return files.close()
        wav.close()
        this.wav = null
        uri = null
        bytes = ByteArray(0)
        at = 0
    }
}

const val TAKE_SCHEME = "rip-take"

fun takeUri(album: String, side: Int, track: Int): Uri = Uri.parse("$TAKE_SCHEME://track/$album/$side/$track")

/**
 * ExoPlayer's shuffle, but songs inserted follow the one before them and those appended come last: played next or
 * queued while shuffled too.
 */
private class Following(private val order: IntArray) : ShuffleOrder by ShuffleOrder.DefaultShuffleOrder(order, 0) {
    override fun cloneAndInsert(insertionIndex: Int, insertionCount: Int): ShuffleOrder {
        val added = insertionIndex until insertionIndex + insertionCount
        if (order.isEmpty()) return Following(added.shuffled().toIntArray())
        val shifted = order.map { if (it >= insertionIndex) it + insertionCount else it }
        val at = if (insertionIndex == order.size) order.size else shifted.indexOf(insertionIndex - 1) + 1
        return Following((shifted.take(at) + added + shifted.drop(at)).toIntArray())
    }

    override fun cloneAndRemove(indexFrom: Int, indexToExclusive: Int) = Following(
        order.filter { it !in indexFrom until indexToExclusive }.map { if (it >= indexToExclusive) it - (indexToExclusive - indexFrom) else it }.toIntArray(),
    )

    override fun cloneAndMove(indexFrom: Int, indexToExclusive: Int, newIndexFrom: Int) = this

    override fun cloneAndSet(count: Int, startIndex: Int) = cloneAndClear().cloneAndInsert(0, count)

    override fun cloneAndClear() = Following(IntArray(0))
}

/** What [PlaybackService] plays, kept in step through a controller. */
class Playback(context: Context) {
    private var controller: MediaController? = null
    var current by mutableStateOf<MediaMetadata?>(null)
        private set
    /** The current item's id: its URI. */
    var currentId by mutableStateOf<String?>(null)
        private set
    var playing by mutableStateOf(false)
        private set
    var shuffle by mutableStateOf(false)
        private set
    var repeat by mutableIntStateOf(Player.REPEAT_MODE_OFF)
        private set
    var queue by mutableStateOf(emptyList<MediaMetadata>())
        private set
    var index by mutableIntStateOf(0)
        private set
    val position get() = controller?.currentPosition ?: 0

    init {
        val future = MediaController.Builder(context, SessionToken(context, ComponentName(context, PlaybackService::class.java))).buildAsync()
        future.addListener({
            controller = future.get().apply {
                addListener(object : Player.Listener {
                    override fun onEvents(player: Player, events: Player.Events) = sync(player)
                })
                sync(this)
            }
        }, ContextCompat.getMainExecutor(context))
    }

    private fun sync(player: Player) {
        current = player.currentMediaItem?.mediaMetadata
        currentId = player.currentMediaItem?.mediaId
        playing = player.isPlaying
        shuffle = player.shuffleModeEnabled
        repeat = player.repeatMode
        queue = List(player.mediaItemCount) { player.getMediaItemAt(it).mediaMetadata }
        index = player.currentMediaItemIndex
    }

    /** Plays `album` from its song `from`, or from a random one shuffled. */
    fun play(album: MusicAlbum, from: Int, shuffled: Boolean = false) {
        val items = album.items(album.songs)
        controller?.run {
            shuffleModeEnabled = shuffled
            setMediaItems(items, if (shuffled) items.indices.random() else from, 0)
            prepare()
            play()
        }
    }

    /**
     * Plays `songs` of `album` after the current one, or after the queue. With nothing to play, playing them next
     * starts them, queueing them only lines them up.
     */
    fun enqueue(album: MusicAlbum, songs: List<Song>, next: Boolean) {
        val items = album.items(songs)
        controller?.run {
            if (mediaItemCount == 0) {
                setMediaItems(items)
                prepare()
                if (next) play()
            } else {
                addMediaItems(if (next) currentMediaItemIndex + 1 else mediaItemCount, items)
            }
        }
    }

    /** Plays `items` from item `from`, `ms` into it, in order. */
    fun play(items: List<MediaItem>, from: Int, ms: Long = 0) {
        controller?.run {
            shuffleModeEnabled = false
            setMediaItems(items, from, ms)
            prepare()
            play()
        }
    }

    private fun MusicAlbum.items(songs: List<Song>) = songs.map { mediaItem(it.uri, it.title, it.artist, title, artist, it.duration, cover) }

    fun toggle() {
        controller?.run { if (isPlaying) pause() else play() }
    }

    fun next() = controller?.seekToNext()

    fun previous() = controller?.seekToPrevious()

    fun seek(ms: Long) = controller?.seekTo(ms)

    fun skipTo(index: Int) = controller?.seekTo(index, 0)

    fun toggleShuffle() {
        controller?.run { shuffleModeEnabled = !shuffleModeEnabled }
    }

    /** Off, then the whole queue, then the one song. */
    fun cycleRepeat() {
        controller?.run { repeatMode = (repeatMode + 2) % 3 }
    }

    fun move(from: Int, to: Int) = controller?.moveMediaItem(from, to)

    fun remove(index: Int) = controller?.removeMediaItem(index)
}

fun mediaItem(uri: Uri, title: String, artist: String, album: String, albumArtist: String, durationMs: Long, cover: ByteArray?): MediaItem {
    val metadata = MediaMetadata.Builder()
        .setTitle(title)
        .setArtist(artist)
        .setAlbumTitle(album)
        .setAlbumArtist(albumArtist)
        .setDurationMs(durationMs)
        .apply { cover?.let { setArtworkData(it, MediaMetadata.PICTURE_TYPE_FRONT_COVER) } }
        .build()
    return MediaItem.Builder().setUri(uri).setMediaId(uri.toString()).setMediaMetadata(metadata).build()
}
