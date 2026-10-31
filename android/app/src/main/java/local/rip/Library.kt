package local.rip

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.text.format.DateUtils
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.documentfile.provider.DocumentFile
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Candidate
import uniffi.rip_ffi.DiscogsAuthorization
import uniffi.rip_ffi.DiscogsToken
import uniffi.rip_ffi.ExportProgress
import uniffi.rip_ffi.Ripper
import uniffi.rip_ffi.Side
import uniffi.rip_ffi.Source
import uniffi.rip_ffi.notRipped
import uniffi.rip_ffi.servePage
import uniffi.rip_ffi.sideName
import uniffi.rip_ffi.speedWarns

/** The albums, kept in step with the ripper's: every change is saved at once. */
class Library(private val context: Context) {
    private val music = File(context.filesDir, "Music")
    private val takes = File(context.filesDir, "Takes")
    private val secrets = Secrets(context)
    private val settings = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    val ripper = Ripper(takes.path, music.path, null)
    val recorder = Recorder(context, this)
    var error by mutableStateOf<String?>(null)
    var albums by mutableStateOf(emptyList<Album>())
        private set
    var discogsConnected by mutableStateOf(false)
        private set
    /** The user's Discogs collection, as last fetched. */
    var collection by mutableStateOf(emptyList<Candidate>())
        private set
    var refreshingCollection by mutableStateOf(false)
        private set
    var acoustidKey by mutableStateOf<String?>(null)
        private set
    var searchDiscogs by mutableStateOf(settings.getBoolean(SEARCH_DISCOGS, true))
        private set
    var searchMusicBrainz by mutableStateOf(settings.getBoolean(SEARCH_MUSICBRAINZ, true))
        private set
    /** Title-cases shouted names read off photos and puts their versions in brackets. */
    var cleanNames by mutableStateOf(settings.getBoolean(CLEAN_NAMES, true))
        private set
    /** Plays the input in the headphones while recording. */
    var listen by mutableStateOf(settings.getBoolean(LISTEN, false))
        private set
    /** Seconds of silence after music that end a recording, 0 for never. */
    var stopAfterSilence by mutableStateOf(settings.getInt(STOP_AFTER_SILENCE, 20))
        private set
    /** Recordings wait for the record to start. */
    var autoStart by mutableStateOf(settings.getBoolean(AUTO_START, false))
        private set
    /** The rate recordings are asked at, 0 for the input's best up to 96 kHz. */
    var sampleRate by mutableStateOf(settings.getInt(SAMPLE_RATE, 48_000))
        private set
    /** The folder the user chose for exports, else MediaStore's Music/Rip. */
    var exports by mutableStateOf(settings.getString(EXPORTS, null)?.let(Uri::parse))
        private set
    /** The albums whose photos are being read again. */
    var readingSleeve by mutableStateOf(emptySet<String>())
        private set
    /** How far each album being exported is. */
    var exporting by mutableStateOf(emptyMap<String, ExportProgress>())
        private set
    /** What to tell the user once a screen closed by itself. */
    var notice by mutableStateOf<String?>(null)

    /** Discogs searches only as a signed-in user. */
    val sources get() = listOfNotNull(Source.DISCOGS.takeIf { searchDiscogs && discogsConnected }, Source.MUSIC_BRAINZ.takeIf { searchMusicBrainz })
    private var discogsAuthorization: DiscogsAuthorization? = null
    private var seeded: String? = null

    init {
        MainScope().launch { albums = background { it.albums() } ?: emptyList() }
        secrets.read(DISCOGS)?.split("\n")?.let { (token, secret) ->
            ripper.setDiscogsToken(token, secret)
            discogsConnected = true
        }
        acoustidKey = secrets.read(ACOUSTID)
        ripper.setAcoustidKey(acoustidKey)
        ripper.setSources(sources)
        ripper.setCleanNames(cleanNames)
        ripper.setMonitor(listen)
        ripper.setStopAfterSilence(stopAfterSilence.toUInt())
        ripper.setSampleRate(sampleRate.toUInt())
        ripper.setAutoStart(autoStart)
        if (discogsConnected) {
            collection = run { ripper.collection() } ?: emptyList()
            MainScope().launch { refreshCollection() }
        }
    }

    suspend fun refreshCollection() {
        refreshingCollection = true
        background { it.refreshCollection() }?.let { collection = it }
        refreshingCollection = false
    }

    /** The releases of the collection no record was named after. */
    val unripped get() = if (discogsConnected) notRipped(collection, albums.mapNotNull { it.discogsId }) else emptyList()

    fun inCollection(album: Album) = collection.any { it.id == album.discogsId }

    suspend fun addToCollection(album: Album) {
        background { it.addToCollection(album.id) }?.let { collection = it }
    }

    /** A new record named after a release of the collection. */
    suspend fun ripFromCollection(release: Candidate): Album? =
        background { it.ripFromCollection(release.id) }?.also { albums = listOf(it) + albums }

    fun startAutomatically(on: Boolean) {
        settings.edit().putBoolean(AUTO_START, on).apply()
        autoStart = on
        ripper.setAutoStart(on)
    }

    fun recordAt(hz: Int) {
        settings.edit().putInt(SAMPLE_RATE, hz).apply()
        sampleRate = hz
        ripper.setSampleRate(hz.toUInt())
    }

    fun listenWhileRecording(on: Boolean) {
        settings.edit().putBoolean(LISTEN, on).apply()
        listen = on
        ripper.setMonitor(on)
    }

    fun stopOnSilenceAfter(seconds: Int) {
        settings.edit().putInt(STOP_AFTER_SILENCE, seconds).apply()
        stopAfterSilence = seconds
        ripper.setStopAfterSilence(seconds.toUInt())
    }

    /** Exports into the tree `uri`, kept allowed across restarts, or into Music/Rip when `null`. */
    fun chooseExports(uri: Uri?) {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        exports?.let { context.contentResolver.releasePersistableUriPermission(it, flags) }
        uri?.let { context.contentResolver.takePersistableUriPermission(it, flags) }
        settings.edit().putString(EXPORTS, uri?.toString()).apply()
        exports = uri
    }

    /** Where exports go, as the user knows it. */
    val exportsName get() = exports?.let { DocumentFile.fromTreeUri(context, it)?.name } ?: "Music/Rip"

    fun album(id: String) = albums.firstOrNull { it.id == id }

    fun cover(album: Album) = album.cover?.let { file(album, it) }

    fun file(album: Album, name: String) = File(takes, "${album.id}/$name")

    /** The page where the user lets Rip use Discogs as them: it comes back to [finishDiscogs]. */
    suspend fun startDiscogs(): Uri? =
        background { it.discogsRequestToken("rip://discogs") }?.let {
            discogsAuthorization = it
            Uri.parse(it.url)
        }

    /** `callback` holds no verifier when the user refused. */
    private fun finishDiscogs(callback: Uri) {
        val authorization = discogsAuthorization ?: return
        val verifier = callback.getQueryParameter("oauth_verifier") ?: return
        discogsAuthorization = null
        MainScope().launch {
            background { it.discogsAccessToken(authorization.token, authorization.secret, verifier) }?.let { token ->
                run { setDiscogsToken(token) }
            }
        }
    }

    fun openedFrom(uri: Uri) {
        when (uri.host) {
            "discogs" -> finishDiscogs(uri)
            "musicbrainz" -> finishMusicBrainz(uri)
        }
    }

    /** A page opening MusicBrainz's release editor filled with the album: it comes back to [finishMusicBrainz]. */
    fun startMusicBrainz(id: String): Uri? = run {
        Uri.parse(servePage(ripper.musicbrainzSeed(id))).also { seeded = id }
    }

    private fun finishMusicBrainz(callback: Uri) {
        val id = seeded ?: return
        val mbid = callback.getQueryParameter("release_mbid") ?: return
        seeded = null
        change { it.setMusicbrainzId(id, mbid) }
    }

    fun setDiscogsToken(token: DiscogsToken?) {
        secrets.write(DISCOGS, token?.let { "${it.token}\n${it.secret}" })
        ripper.setDiscogsToken(token?.token, token?.secret)
        discogsConnected = token != null
        ripper.setSources(sources)
        ripper.forgetCollection()
        collection = emptyList()
        if (discogsConnected) MainScope().launch { refreshCollection() }
    }

    fun setSearch(discogs: Boolean = searchDiscogs, musicBrainz: Boolean = searchMusicBrainz) {
        settings.edit().putBoolean(SEARCH_DISCOGS, discogs).putBoolean(SEARCH_MUSICBRAINZ, musicBrainz).apply()
        searchDiscogs = discogs
        searchMusicBrainz = musicBrainz
        ripper.setSources(sources)
    }

    fun cleanNames(on: Boolean) {
        settings.edit().putBoolean(CLEAN_NAMES, on).apply()
        cleanNames = on
        ripper.setCleanNames(on)
    }

    fun saveAcoustidKey(key: String?) {
        secrets.write(ACOUSTID, key)
        ripper.setAcoustidKey(key)
        acoustidKey = key
    }

    fun create(): Album? = run { ripper.createAlbum().also { albums = listOf(it) + albums } }

    fun delete(album: Album) = run {
        ripper.deleteAlbum(album.id)
        albums = albums.filter { it.id != album.id }
    }

    /** Reads all the album's photos again, past the screen that asked for it. */
    fun readSleeve(id: String) {
        readingSleeve += id
        MainScope().launch {
            changeInBackground { it.applyPhotos(id, emptyList()) }
            readingSleeve -= id
        }
    }

    /** Exports the album past the screen that asked for it, and tells the user once done. */
    fun export(id: String) {
        exporting += id to ExportProgress(emptyList(), null)
        MainScope().launch {
            while (id in exporting) {
                delay(250)
                if (id in exporting) ripper.exportProgress(id)?.let { exporting += id to it }
            }
        }
        MainScope().launch {
            val exported = background { encodeAndFile(id) }
            exporting -= id
            exported?.let {
                notice = "${album(id)?.title?.ifEmpty { null } ?: "Untitled"}: ${trackCount(it)} exported into $exportsName"
                background { ripper -> ripper.albums() }?.let { albums = it }
            }
        }
    }

    /** Runs a ripper call that returns the album it changed; on a failure, the albums are read again. */
    fun change(body: (Ripper) -> Album) = update(run { body(ripper) })

    /** `change` off the main thread, for the calls that block. */
    suspend fun changeInBackground(body: (Ripper) -> Album) = update(background(body))

    private fun update(album: Album?) {
        if (album != null) albums = albums.map { if (it.id == album.id) album else it } else run { albums = ripper.albums() }
    }

    /** `run` off the main thread, for the calls that block. */
    suspend fun <T> background(body: (Ripper) -> T): T? {
        val result = withContext(Dispatchers.IO) { runCatching { body(ripper) } }
        return run { result.getOrThrow() }
    }

    fun <T> run(body: () -> T): T? = try {
        body()
    } catch (e: Exception) {
        error = e.message ?: e.toString()
        null
    }

    /**
     * Encodes the album's tracks, then files them into the folder the user chose, else into the shared Music folder
     * under `Rip/`, where other apps find them: the app's own files are out of their reach. Blocks: call it off the
     * main thread.
     */
    private fun encodeAndFile(id: String): Int {
        val resolver = context.contentResolver
        val collection = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val exported = ripper.export(id)
        val tree = exports?.let { DocumentFile.fromTreeUri(context, it) }
        for (track in exported) {
            val file = File(music, "${track.folder}/${track.name}")
            if (tree != null) {
                val folder = track.folder.split("/").fold(tree) { parent, name ->
                    parent.findFile(name) ?: parent.createDirectory(name) ?: error("Could not create $name")
                }
                // An export done again replaces the tracks filed before. Untyped, the name is kept as it is.
                folder.findFile(file.name)?.delete()
                val document = folder.createFile("application/octet-stream", file.name) ?: error("Could not create ${file.name}")
                resolver.openOutputStream(document.uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
                file.delete()
                continue
            }
            val folder = "${Environment.DIRECTORY_MUSIC}/Rip/${track.folder}/"
            // An export done again replaces the tracks this app filed before.
            resolver.delete(
                collection,
                "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
                arrayOf(folder, file.name),
            )
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
                put(MediaStore.MediaColumns.MIME_TYPE, if (file.extension == "m4a") "audio/mp4" else "audio/flac")
                put(MediaStore.MediaColumns.RELATIVE_PATH, folder)
            }
            val uri = resolver.insert(collection, values) ?: error("MediaStore refused ${file.name}")
            resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
            file.delete()
        }
        return exported.size
    }
}

private const val DISCOGS = "discogs"
private const val ACOUSTID = "acoustid"
private const val SEARCH_DISCOGS = "searchDiscogs"
private const val SEARCH_MUSICBRAINZ = "searchMusicBrainz"
private const val CLEAN_NAMES = "cleanNames"
private const val LISTEN = "listen"
private const val STOP_AFTER_SILENCE = "stopAfterSilence"
private const val SAMPLE_RATE = "sampleRate"
private const val AUTO_START = "autoStart"
private const val EXPORTS = "exports"

fun trackCount(count: Int): String = if (count == 1) "1 track" else "$count tracks"

fun duration(frames: ULong, rate: UInt): String = DateUtils.formatElapsedTime((frames / maxOf(rate, 1u).toULong()).toLong())

/** Why side `index` may not sound as cut, when it is worth saying. */
fun speedWarning(side: Side, index: Int): String? {
    val speed = side.speed?.takeIf { speedWarns(it) } ?: return null
    val name = sideName(index.toUInt())
    if (speed.wrongRpm) {
        return if (speed.ratio > 1) "Side $name was likely played at 45 instead of 33" else "Side $name was likely played at 33 instead of 45"
    }
    val lengths = speed.lengths ?: return null
    val percent = Math.round(kotlin.math.abs(1 / lengths - 1) * 100)
    return "Side $name lasts $percent % ${if (lengths < 1) "longer" else "shorter"} than the release says: check the speed or the split"
}
