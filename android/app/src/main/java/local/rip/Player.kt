package local.rip

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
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
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionToken

/** Plays the music library on, with its notification, the lock screen's and the headset's controls. */
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val music = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()
        // Audio focus leaves recording alone: neither the input nor the monitor holds any.
        val player = ExoPlayer.Builder(this).setAudioAttributes(music, true).setHandleAudioBecomingNoisy(true).build()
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

/** What [PlaybackService] plays, kept in step through a controller. */
class Playback(context: Context) {
    private var controller: MediaController? = null
    var current by mutableStateOf<MediaMetadata?>(null)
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
        playing = player.isPlaying
        shuffle = player.shuffleModeEnabled
        repeat = player.repeatMode
        queue = List(player.mediaItemCount) { player.getMediaItemAt(it).mediaMetadata }
        index = player.currentMediaItemIndex
    }

    /** Plays `album` from its song `from`, or from a random one shuffled. */
    fun play(album: MusicAlbum, from: Int, shuffled: Boolean = false) {
        val items = album.songs.map { song ->
            val metadata = MediaMetadata.Builder()
                .setTitle(song.title)
                .setArtist(song.artist)
                .setAlbumTitle(album.title)
                .setAlbumArtist(album.artist)
                .setDurationMs(song.duration)
                .apply { album.cover?.let { setArtworkData(it, MediaMetadata.PICTURE_TYPE_FRONT_COVER) } }
                .build()
            MediaItem.Builder().setUri(song.uri).setMediaId(song.uri.toString()).setMediaMetadata(metadata).build()
        }
        controller?.run {
            shuffleModeEnabled = shuffled
            setMediaItems(items, if (shuffled) items.indices.random() else from, 0)
            prepare()
            play()
        }
    }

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
