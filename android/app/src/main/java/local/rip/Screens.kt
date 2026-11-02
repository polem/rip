package local.rip

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Album
import androidx.compose.material.icons.filled.LibraryMusic
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.media3.common.MediaItem
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.ExportState
import uniffi.rip_ffi.Format
import uniffi.rip_ffi.Input
import uniffi.rip_ffi.LevelAdvice
import uniffi.rip_ffi.Side
import uniffi.rip_ffi.Status
import uniffi.rip_ffi.exportState
import uniffi.rip_ffi.exportedArtist
import uniffi.rip_ffi.exportedTitle
import uniffi.rip_ffi.phonoInput
import uniffi.rip_ffi.sideName
import uniffi.rip_ffi.speedWarning
import uniffi.rip_ffi.trackPosition

private sealed interface Screen {
    data object Albums : Screen
    data class AlbumScreen(val id: String) : Screen
    data class Record(val id: String) : Screen
    data class SideScreen(val id: String, val index: Int) : Screen
    data class SoundMatch(val id: String, val side: Int, val track: Int) : Screen
    data object Settings : Screen
    data object Collection : Screen
}

@Composable
fun Screens(library: Library, music: Music, playback: Playback) {
    var screen by remember { mutableStateOf<Screen>(Screen.Albums) }
    var inLibrary by remember { mutableStateOf(false) }
    var shelf by remember { mutableStateOf<MusicAlbum?>(null) }
    var nowPlaying by remember { mutableStateOf(false) }
    BackHandler(nowPlaying || inLibrary || screen != Screen.Albums) {
        when {
            nowPlaying -> nowPlaying = false
            inLibrary -> if (shelf != null) shelf = null else inLibrary = false
            else -> screen = when (val s = screen) {
                is Screen.Record -> Screen.AlbumScreen(s.id)
                is Screen.SideScreen -> Screen.AlbumScreen(s.id)
                is Screen.SoundMatch -> Screen.SideScreen(s.id, s.side)
                else -> Screen.Albums
            }
        }
    }
    val recorder = library.recorder
    // A side stopping leaves the screen in sight alone, but for its own record screen: that goes back to the album.
    DisposableEffect(recorder) {
        recorder.stopped = { id -> if (screen == Screen.Record(id)) screen = Screen.AlbumScreen(id) }
        onDispose { recorder.stopped = null }
    }
    LaunchedEffect(inLibrary) { if (inLibrary) music.refresh() }
    Scaffold(
        bottomBar = {
            Column {
                recorder.album?.takeIf { recorder.recording && !recorder.listening && (inLibrary || nowPlaying || screen != Screen.Record(it)) }?.let { id ->
                    RecordingBanner(recorder) {
                        inLibrary = false
                        nowPlaying = false
                        screen = Screen.Record(id)
                    }
                }
                if (!nowPlaying) MiniPlayer(playback) { nowPlaying = true }
                NavigationBar {
                    listOf(false to "Records", true to "Library").forEach { (library, label) ->
                        NavigationBarItem(
                            inLibrary == library && !nowPlaying,
                            {
                                inLibrary = library
                                nowPlaying = false
                            },
                            { Icon(if (library) Icons.Filled.LibraryMusic else Icons.Filled.Album, null) },
                            label = { Text(label) },
                        )
                    }
                }
            }
        },
    ) { padding ->
        Box(Modifier.padding(padding).consumeWindowInsets(padding)) {
            when {
                nowPlaying -> NowPlayingScreen(playback)
                inLibrary -> shelf?.let { AlbumPage(it, playback) } ?: LibraryScreen(music, playback) { shelf = it }
                else -> when (val s = screen) {
                    Screen.Albums -> AlbumsScreen(library, settings = { screen = Screen.Settings }, collection = { screen = Screen.Collection }) { screen = Screen.AlbumScreen(it) }
                    // One recording at a time: another album's Record goes back to the one going on.
                    is Screen.AlbumScreen -> AlbumScreen(
                        library,
                        music,
                        playback,
                        s.id,
                        record = { screen = Screen.Record(recorder.album ?: s.id) },
                        back = { screen = Screen.Albums },
                    ) { screen = Screen.SideScreen(s.id, it) }
                    is Screen.Record -> RecordScreen(library, s.id)
                    is Screen.SideScreen -> SideScreen(library, s.id, s.index) { screen = Screen.SoundMatch(s.id, s.index, it) }
                    is Screen.SoundMatch -> SoundMatchScreen(library, s.id, s.side, s.track) { screen = Screen.SideScreen(s.id, s.side) }
                    Screen.Settings -> SettingsScreen(library)
                    Screen.Collection -> CollectionScreen(library) { screen = Screen.AlbumScreen(it) }
                }
            }
        }
    }
    library.error?.let {
        AlertDialog(
            onDismissRequest = { library.error = null },
            confirmButton = { TextButton({ library.error = null }) { Text("OK") } },
            title = { Text("Error") },
            text = { Text(it) },
        )
    }
    library.notice?.let {
        AlertDialog(
            onDismissRequest = { library.notice = null },
            confirmButton = { TextButton({ library.notice = null }) { Text("OK") } },
            text = { Text(it) },
        )
    }
}

/** Where the side being recorded is at, on every other screen: tapping it goes back to its record screen. */
@Composable
private fun RecordingBanner(recorder: Recorder, open: () -> Unit) {
    val status = recorder.status
    Text(
        if (recorder.armed || status == null) "Waiting for the record…" else "Recording side ${sideName(recorder.side.toUInt())} · ${duration(status.frames, status.rate)}",
        Modifier.fillMaxWidth().background(Color(0xFFC62828)).clickable(onClick = open).padding(horizontal = 16.dp, vertical = 8.dp),
        color = Color.White,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Page(title: String, actions: @Composable RowScope.() -> Unit = {}, bottom: @Composable () -> Unit = {}, scrolls: Boolean = false, content: @Composable () -> Unit) {
    Scaffold(topBar = { TopAppBar(title = { Text(title) }, actions = actions) }, bottomBar = bottom) { padding ->
        val column = Modifier.padding(padding).padding(horizontal = 16.dp).fillMaxSize()
        Column(if (scrolls) column.verticalScroll(rememberScrollState()) else column) { content() }
    }
}

@Composable
private fun AlbumsScreen(library: Library, settings: () -> Unit, collection: () -> Unit, open: (String) -> Unit) = Page("Records") {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button({ library.create()?.let { open(it.id) } }) { Text("New record") }
        OutlinedButton(settings) { Text("Settings") }
    }
    val unripped = library.unripped
    LazyColumn {
        if (unripped.isNotEmpty()) {
            item {
                Text("In your collection, not ripped · ${unripped.size}", Modifier.fillMaxWidth().clickable(onClick = collection).padding(vertical = 12.dp), style = MaterialTheme.typography.titleMedium)
                HorizontalDivider()
            }
        }
        items(library.albums, key = { it.id }) { album ->
            Column(Modifier.fillMaxWidth().clickable { open(album.id) }.padding(vertical = 12.dp)) {
                Text(album.title.ifEmpty { "Untitled" }, style = MaterialTheme.typography.titleMedium)
                Text(album.artist.ifEmpty { "Unknown artist" }, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (album.id in library.exporting) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 4.dp))
            }
            HorizontalDivider()
        }
    }
}

@Composable
private fun AlbumScreen(library: Library, music: Music, playback: Playback, id: String, record: () -> Unit, back: () -> Unit, openSide: (Int) -> Unit) {
    val album = library.album(id) ?: return
    val context = LocalContext.current
    val haptic = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val identification = remember(id) { Identification(library, context, id, scope) }
    val pickFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> uri?.let { library.recorder.importSide(id, it) } }
    var analysing by remember { mutableStateOf(false) }
    var confirmingSubmission by remember { mutableStateOf(false) }
    var submitting by remember { mutableStateOf(false) }
    var submitted by remember { mutableStateOf<Int?>(null) }
    var confirmingSeed by remember { mutableStateOf(false) }
    var confirmingDelete by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var tab by rememberSaveable(id) { mutableIntStateOf(if (album.sides.isEmpty() && album.discogsId == null && album.musicbrainzId == null) 1 else 0) }
    val busy = library.recorder.album == id
    var exportedAt by remember(id) { mutableStateOf(album.lastExport?.at) }
    LaunchedEffect(album.lastExport?.at) {
        if (album.lastExport?.at != exportedAt) haptic.performHapticFeedback(HapticFeedbackType.Confirm)
        exportedAt = album.lastExport?.at
    }
    // Measured ahead, a track played from its take is normalised from its start: a take that cannot be measured fails
    // as it plays.
    LaunchedEffect(id, album.lastExport?.at) {
        if (exportState(album) is ExportState.Current) {
            if (music.exported(album) == null) music.refresh()
        } else if (album.sides.any { library.file(album, it.file).exists() }) {
            withContext(Dispatchers.IO) { runCatching { library.ripper.measureGain(id) } }
        }
    }
    Page(album.title.ifEmpty { "Untitled" }, actions = {
        Box {
            IconButton({ menu = true }) { Icon(Icons.Filled.MoreVert, "More") }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem(
                    { Text(if (analysing) "Analysing…" else "Analyse tempo, key and speed") },
                    {
                        menu = false
                        analysing = true
                        scope.launch {
                            library.changeInBackground { it.analyse(id) }
                            analysing = false
                        }
                    },
                    enabled = !analysing && album.sides.isNotEmpty() && !busy,
                )
                DropdownMenuItem(
                    { Text(if (submitting) "Sending…" else "Send fingerprints to AcoustID") },
                    {
                        menu = false
                        confirmingSubmission = true
                    },
                    enabled = !submitting && album.sides.any { side -> side.tracks.any { it.musicbrainzRecording != null } },
                )
                if (album.musicbrainzId == null) {
                    DropdownMenuItem({ Text("Add to MusicBrainz") }, {
                        menu = false
                        confirmingSeed = true
                    })
                }
                DropdownMenuItem(
                    { Text("Delete record", color = MaterialTheme.colorScheme.error) },
                    {
                        menu = false
                        confirmingDelete = true
                    },
                    enabled = !busy && id !in library.exporting,
                )
            }
        }
    }) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            AlbumHeader(library, album, record, identify = { tab = 1 }) {
                // The exported tracks, read again: the library may not hold them yet, or hold them as exported before.
                scope.launch {
                    music.refresh()
                    music.exported(album)?.let { playback.play(it, 0) }
                }
            }
            if (analysing) {
                Text("Analysing tempo, key and speed…", style = MaterialTheme.typography.bodySmall)
                LinearProgressIndicator(Modifier.fillMaxWidth().padding(bottom = 8.dp))
            }
            SecondaryTabRow(tab, Modifier.padding(bottom = 8.dp)) {
                listOf("Sides", "Details", "Sound").forEachIndexed { index, name ->
                    Tab(tab == index, { tab = index }, text = { Text(name) })
                }
            }
            when (tab) {
                0 -> AlbumSides(library, music, playback, album, record, { pickFile.launch(arrayOf("audio/*")) }, openSide)
                1 -> AlbumDetails(library, album, identification)
                else -> {
                    SoundControls(album.sound) { sound -> library.change { it.setSound(id, null, sound) } }
                    Spacer(Modifier.height(16.dp))
                    Text("Format", style = MaterialTheme.typography.titleMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf(Format.FLAC to "FLAC", Format.ALAC to "ALAC").forEach { (format, label) ->
                            FilterChip(album.format == format, { library.change { it.setFormat(id, format) } }, { Text(label) })
                        }
                    }
                    Text("Exports to ${library.exportsName}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
    IdentificationSheets(library, album, identification)
    if (confirmingDelete) {
        AlertDialog(
            onDismissRequest = { confirmingDelete = false },
            confirmButton = {
                TextButton({
                    confirmingDelete = false
                    if (library.delete(album) != null) back()
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton({ confirmingDelete = false }) { Text("Cancel") } },
            title = { Text("Delete this record?") },
            text = { Text("Its recorded sides and photos are deleted. Exported tracks stay in your music folder.") },
        )
    }
    if (confirmingSubmission) {
        AlertDialog(
            onDismissRequest = { confirmingSubmission = false },
            confirmButton = {
                TextButton({
                    confirmingSubmission = false
                    submitting = true
                    scope.launch {
                        submitted = library.background { it.submitFingerprints(id) }?.size
                        submitting = false
                    }
                }) { Text("Send") }
            },
            dismissButton = { TextButton({ confirmingSubmission = false }) { Text("Cancel") } },
            title = { Text("Send fingerprints to AcoustID?") },
            text = { Text("Each track identified on MusicBrainz is sent as its audio fingerprint, length and MusicBrainz recording id, in the name of your AcoustID account.") },
        )
    }
    submitted?.let {
        AlertDialog(
            onDismissRequest = { submitted = null },
            confirmButton = { TextButton({ submitted = null }) { Text("OK") } },
            title = { Text("Sent") },
            text = { Text("$it fingerprints submitted to AcoustID") },
        )
    }
    if (confirmingSeed) {
        AlertDialog(
            onDismissRequest = { confirmingSeed = false },
            confirmButton = {
                TextButton({
                    confirmingSeed = false
                    library.startMusicBrainz(id)?.let { CustomTabsIntent.Builder().build().launchUrl(context, it) }
                }) { Text("Open MusicBrainz") }
            },
            dismissButton = { TextButton({ confirmingSeed = false }) { Text("Cancel") } },
            title = { Text("Add to MusicBrainz?") },
            text = { Text("Opens MusicBrainz's release editor filled with this record and its measured track lengths. Nothing is added until you submit it there.") },
        )
    }
}

@Composable
private fun AlbumHeader(library: Library, album: Album, record: () -> Unit, identify: () -> Unit, play: () -> Unit) {
    val progress = library.exporting[album.id]
    Row(Modifier.padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        // Applying another release rewrites the same file.
        Picture(listOf(album.cover, album.discogsId ?: album.musicbrainzId), Modifier.size(120.dp).clip(RoundedCornerShape(16.dp))) {
            library.cover(album)?.let { BitmapFactory.decodeFile(it.path) }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(album.title.ifEmpty { "Untitled" }, style = MaterialTheme.typography.titleLarge, maxLines = 2)
            Text(album.artist.ifEmpty { "Unknown artist" }, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            val release = listOf(album.year, listOf(album.label, album.catalogueNumber).filter { it.isNotEmpty() }.joinToString(" "))
                .filter { it.isNotEmpty() }
                .joinToString(" · ")
            if (release.isNotEmpty()) Text(release, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            Text(
                if (album.discogsId != null) "Discogs" else if (album.musicbrainzId != null) "MusicBrainz" else "Unidentified",
                Modifier.background(MaterialTheme.colorScheme.surfaceVariant, CircleShape).padding(horizontal = 8.dp, vertical = 2.dp),
                style = MaterialTheme.typography.labelMedium,
            )
            Spacer(Modifier.height(4.dp))
            when {
                library.recorder.album == album.id && library.recorder.importing != null -> {
                    val recorder = library.recorder
                    Text("Importing side ${sideName(recorder.side.toUInt())}…", style = MaterialTheme.typography.bodySmall)
                    recorder.imported?.let { LinearProgressIndicator({ it }, Modifier.fillMaxWidth()) } ?: LinearProgressIndicator(Modifier.fillMaxWidth())
                    TextButton({ recorder.stop(cancel = true) }, enabled = !recorder.busy) { Text("Cancel") }
                }
                library.recorder.album != null || album.sides.isEmpty() -> Button(record) {
                    val recorder = library.recorder
                    Text(
                        when {
                            recorder.album.let { it != null && it != album.id } -> "Go to the recording"
                            recorder.album == album.id && recorder.recording -> "Recording side ${sideName(recorder.side.toUInt())}"
                            else -> "Record side ${sideName(album.sides.size.toUInt())}"
                        },
                    )
                }
                progress != null -> {
                    Text("Exporting…", style = MaterialTheme.typography.bodySmall)
                    if (progress.tracks.isEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
                    else LinearProgressIndicator({ progress.tracks.average().toFloat() }, Modifier.fillMaxWidth())
                }
                album.discogsId == null && album.musicbrainzId == null && album.title.isBlank() -> Button(identify) { Text("Identify") }
                else -> when (val state = exportState(album)) {
                    is ExportState.Current -> {
                        Button(play) { Text("Play") }
                        Text(
                            "✓ Exported ${DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(state.at.toLong() * 1000))}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    else -> {
                        Button({ library.export(album.id) }) { Text(if (state is ExportState.Outdated) "Export again" else "Export") }
                        Text(
                            if (album.format == Format.FLAC) "FLAC" else "ALAC",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AlbumSides(library: Library, music: Music, playback: Playback, album: Album, record: () -> Unit, importFile: () -> Unit, openSide: (Int) -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val cover = remember(album.cover) { library.cover(album)?.takeIf { it.exists() }?.readBytes() }
    val items = trackItems(library, music, album, cover)
    val queue = items.flatten().filterNotNull()
    val play = { item: MediaItem, ms: Long -> playback.play(queue, queue.indexOf(item), ms) }
    album.sides.forEachIndexed { index, side ->
        val name = sideName(index.toUInt())
        var menu by remember { mutableStateOf(false) }
        Column(Modifier.fillMaxWidth().clickable { openSide(index) }.padding(top = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Side $name", style = MaterialTheme.typography.titleMedium)
                    Text("${trackCount(side.tracks.size)} · ${duration(side.frames, side.rate)}", style = MaterialTheme.typography.bodySmall, color = secondary)
                }
                Box {
                    IconButton({ menu = true }) { Icon(Icons.Filled.MoreVert, "Side $name options") }
                    DropdownMenu(menu, { menu = false }) {
                        // The take in progress becomes the next side: deleting one would move it.
                        DropdownMenuItem({ Text("Delete side", color = MaterialTheme.colorScheme.error) }, {
                            menu = false
                            library.change { it.deleteSide(album.id, index.toUInt()) }
                        }, enabled = library.recorder.album != album.id)
                    }
                }
            }
            side.speed?.let { speedWarning(it, index.toUInt()) }?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            SideStrip(library, playback, album.id, index, side, items[index], play)
        }
        side.tracks.forEachIndexed { number, track ->
            val item = items[index][number]
            Row(
                Modifier.fillMaxWidth().clickable(item != null) { item?.let { play(it, 0) } }.padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("$name${number + 1}", Modifier.width(32.dp), color = secondary)
                Text(
                    track.title.ifEmpty { "Track ${number + 1}" },
                    Modifier.weight(1f),
                    color = if (item != null && item.mediaId == playback.currentId) MaterialTheme.colorScheme.primary else Color.Unspecified,
                    maxLines = 1,
                )
                Tempo(track.bpm, track.key)
                Text(duration(track.end - track.start, side.rate), color = secondary)
            }
        }
        HorizontalDivider(Modifier.padding(top = 8.dp))
    }
    Row(Modifier.padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(record) { Text("Record side ${sideName(album.sides.size.toUInt())}") }
        if (library.recorder.album == null) OutlinedButton(importFile) { Text("Import side from file…") }
    }
}

/** The library's album the record was exported as. */
private fun Music.exported(album: Album): MusicAlbum? {
    val (artist, title) = exportedArtist(album.artist) to exportedTitle(album.title)
    return albums.find { it.artist == artist && it.title == title }
}

/**
 * What each track plays, side by side: its exported song while the export is current, else its take through the
 * record's sound, nothing without either.
 */
private fun trackItems(library: Library, music: Music, album: Album, cover: ByteArray?): List<List<MediaItem?>> {
    val exported = if (exportState(album) is ExportState.Current) {
        music.exported(album)?.songs.orEmpty()
    } else emptyList()
    return album.sides.mapIndexed { index, side ->
        val take = library.file(album, side.file).exists()
        side.tracks.mapIndexed { number, track ->
            val position = trackPosition(index.toUInt(), number.toUInt(), side.tracks.size.toUInt())
            val song = exported.find { it.file.startsWith("$position - ") }
            when {
                song != null -> mediaItem(song.uri, song.title, song.artist, album.title, album.artist, song.duration, cover)
                take -> mediaItem(
                    takeUri(album.id, index, number),
                    track.title.ifEmpty { "Track ${number + 1}" },
                    track.artist.ifEmpty { album.artist },
                    album.title,
                    album.artist,
                    ((track.end - track.start) * 1000u / side.rate).toLong(),
                    cover,
                )
                else -> null
            }
        }
    }
}

/**
 * The whole side's waveform, from its stored levels, its cuts marked: blank until loaded, or when they fail to be.
 * While one of its tracks plays, the part played is tinted up to the playhead, and a tap seeks there.
 */
@Composable
private fun SideStrip(library: Library, playback: Playback, id: String, index: Int, side: Side, items: List<MediaItem?>, play: (MediaItem, Long) -> Unit) {
    val peaks by produceState(emptyList<Float>(), id, index, side.frames) {
        value = withContext(Dispatchers.IO) { runCatching { library.ripper.overview(id, index.toUInt(), 0u, side.frames, 240u) }.getOrDefault(emptyList()) }
    }
    val playing = items.indexOfFirst { it != null && it.mediaId == playback.currentId }.takeIf { it >= 0 }
    var position by remember { mutableLongStateOf(0) }
    if (playing != null) LaunchedEffect(playing) { while (true) withFrameMillis { position = playback.position } }
    Waveform(
        peaks,
        side.tracks.drop(1).map { it.start.toFloat() / side.frames.toFloat() },
        MaterialTheme.colorScheme.outline,
        MaterialTheme.colorScheme.primary,
        2f,
        Modifier.fillMaxWidth().height(56.dp).padding(vertical = 4.dp).then(
            if (playing == null) Modifier
            else Modifier.pointerInput(items) {
                detectTapGestures { offset ->
                    val frame = (offset.x / size.width * side.frames.toFloat()).toULong()
                    val number = side.tracks.indexOfFirst { frame < it.end }.takeIf { it >= 0 } ?: return@detectTapGestures
                    val item = items[number] ?: return@detectTapGestures
                    val ms = ((maxOf(frame, side.tracks[number].start) - side.tracks[number].start) * 1000u / side.rate).toLong()
                    if (item.mediaId == playback.currentId) playback.seek(ms) else play(item, ms)
                }
            },
        ),
        playing?.let {
            val start = side.tracks[it].start.toFloat() / side.frames.toFloat()
            start to start + position * side.rate.toFloat() / 1000f / side.frames.toFloat()
        },
    )
}

/**
 * [peaks] as bars, with a line at each of [cuts], fractions of the width, and the part [played] of a track tinted,
 * from its start to the playhead.
 */
@Composable
private fun Waveform(peaks: List<Float>, cuts: List<Float>, bar: Color, cut: Color, cutWidth: Float, modifier: Modifier, played: Pair<Float, Float>? = null) {
    val playhead = MaterialTheme.colorScheme.onSurface
    Canvas(modifier) {
        val step = size.width / peaks.size
        val tinted = played?.let { (from, to) -> size.width * from..size.width * to.coerceIn(from, 1f) }
        peaks.forEachIndexed { i, peak ->
            val height = maxOf(peak * size.height, 1f)
            val color = if (tinted != null && i * step in tinted) cut.copy(alpha = 0.75f) else bar
            drawRect(color, Offset(i * step, (size.height - height) / 2), Size(maxOf(step - 0.5f, 0.5f), height))
        }
        cuts.forEach { drawRect(cut, Offset(size.width * it - cutWidth / 2, 0f), Size(cutWidth, size.height)) }
        tinted?.let { drawRect(playhead, Offset(it.endInclusive - 1f, 0f), Size(2f, size.height)) }
    }
}

/** The Camelot wheel's colours, by the analyser's key names: minor keys on the inner ring (A), major on the outer (B). */
private val camelot = mapOf(
    "G#m" to 0xFF56F1DA, "B" to 0xFF01EDCA, "D#m" to 0xFF7DF2AA, "F#" to 0xFF3CEE81, "A#m" to 0xFFAEF589, "C#" to 0xFF86F24F,
    "Fm" to 0xFFE8DAA1, "G#" to 0xFFDFCA73, "Cm" to 0xFFFDBFA7, "D#" to 0xFFFFA07C, "Gm" to 0xFFFDAFB7, "A#" to 0xFFFF8C92,
    "Dm" to 0xFFFDAACC, "F" to 0xFFFF7AB4, "Am" to 0xFFF2ABE4, "C" to 0xFFEE82D9, "Em" to 0xFFDDB4FD, "G" to 0xFFCE8FFF,
    "Bm" to 0xFFBED0FC, "D" to 0xFF9FB6FF, "F#m" to 0xFFA9E1FC, "A" to 0xFF7FD3FF, "C#m" to 0xFF8EEEF0, "E" to 0xFF57E8EB,
)

/** A track's tempo and its key on the Camelot wheel's colour. */
@Composable
private fun Tempo(bpm: Double?, key: String?) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        bpm?.let { Text("${Math.round(it)} BPM", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        key?.takeIf { it.isNotEmpty() }?.let {
            Text(
                it,
                Modifier.background(Color(camelot[it] ?: 0xFFD1D1D6), RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 2.dp),
                color = Color(0xFF1C1C1F),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Bold,
            )
        }
    }
}

@Composable
private fun RecordScreen(library: Library, id: String) {
    val context = LocalContext.current
    val recorder = library.recorder
    val inputs = remember { recorder.inputs() }
    val input = recorder.input
    val pairs = recorder.pairs
    val recording = recorder.recording
    val busy = recorder.busy
    val status = recorder.status
    val armed = recorder.armed
    val listening = recorder.listening
    var readingLabel by remember { mutableStateOf(false) }
    var listenOnly by remember { mutableStateOf(false) }
    val checklistPrefs = remember { context.getSharedPreferences("checklist", Context.MODE_PRIVATE) }
    var checklistShown by remember { mutableStateOf(!checklistPrefs.getBoolean("hidden", false)) }

    fun granted(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    // Recording goes on without the notification, which only shows the foreground service.
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (granted(Manifest.permission.RECORD_AUDIO)) recorder.start(id, listenOnly) else library.error = "Rip may not use the microphone: allow it in Settings."
    }

    fun record(listen: Boolean = false) {
        listenOnly = listen
        val needed = listOfNotNull(
            Manifest.permission.RECORD_AUDIO,
            Manifest.permission.POST_NOTIFICATIONS.takeIf { Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU },
        ).filterNot(::granted)
        if (needed.isEmpty()) recorder.start(id, listen) else permissions.launch(needed.toTypedArray())
    }

    // Opens the input: armed with Auto-start, else only listened to with Listen.
    fun open() {
        if (library.autoStart) record() else if (library.listen) record(listen = true)
    }

    // Opens the input again on the input, pair and settings chosen, while nothing was taken yet.
    fun reopen() {
        if (busy || recorder.capturing) return
        if (armed) recorder.disarm(::open) else open()
    }

    // Coming back to a recording goes on with it. Leaving one only listened to closes its input, which nothing waits on.
    DisposableEffect(id) {
        if (recorder.album == null) open()
        onDispose { if (recorder.listening) recorder.disarm() }
    }

    fun choose(chosen: Input?) {
        recorder.choose(chosen)
        if (chosen != null && phonoInput(chosen.name, 1u) != null) Traktor.askPermission(context)
        reopen()
    }

    val stops = recording && !listening && !armed
    val stop = @Composable {
        Button(
            enabled = !busy && !(readingLabel && !recording),
            onClick = {
                when {
                    stops -> recorder.stop()
                    recording -> recorder.begin()
                    else -> record()
                }
            },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        ) { Text(if (stops) "Stop" else if (armed && !listening) "Record now" else "Record") }
    }
    Page("Record side", bottom = stop, scrolls = true) {
        if (checklistShown && library.album(id)?.sides?.isEmpty() == true) {
            Checklist(done = { checklistShown = false }, hide = {
                checklistPrefs.edit().putBoolean("hidden", true).apply()
                checklistShown = false
            })
            Spacer(Modifier.height(16.dp))
        }
        Text("Input", style = MaterialTheme.typography.titleMedium)
        Row(verticalAlignment = Alignment.CenterVertically) {
            RadioButton(input == null, { choose(null) }, enabled = !busy && (!recording || armed))
            Text("Default")
        }
        inputs.forEach {
            Row(verticalAlignment = Alignment.CenterVertically) {
                RadioButton(input == it, { choose(it) }, enabled = !busy && (!recording || armed))
                Text("${it.name} (${it.channels} ch)")
            }
        }
        if (pairs.size > 1) {
            Spacer(Modifier.height(16.dp))
            Text("Channels", style = MaterialTheme.typography.titleMedium)
            pairs.forEachIndexed { i, name ->
                var menu by remember { mutableStateOf(false) }
                var renaming by remember { mutableStateOf<String?>(null) }
                Row(Modifier.combinedClickable(onLongClick = { menu = true }) {}, verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(recorder.pair == i, {
                        recorder.choosePair(i)
                        reopen()
                    }, enabled = !busy && (!recording || armed))
                    Text(name)
                    DropdownMenu(menu, { menu = false }) {
                        DropdownMenuItem({ Text("Rename…") }, {
                            menu = false
                            renaming = name
                        })
                        if (recorder.renamed(i)) {
                            DropdownMenuItem({ Text("Reset name") }, {
                                menu = false
                                recorder.rename(i, null)
                            })
                        }
                    }
                }
                renaming?.let { typed ->
                    AlertDialog(
                        onDismissRequest = { renaming = null },
                        confirmButton = {
                            TextButton({
                                recorder.rename(i, typed)
                                renaming = null
                            }) { Text("Rename") }
                        },
                        dismissButton = { TextButton({ renaming = null }) { Text("Cancel") } },
                        title = { Text("Rename these channels") },
                        text = { OutlinedTextField(typed, { renaming = it }, singleLine = true) },
                    )
                }
            }
        }
        Spacer(Modifier.height(16.dp))
        Meter("L", status?.leftDb ?: -90f)
        Meter("R", status?.rightDb ?: -90f)
        when (status?.levelAdvice) {
            LevelAdvice.HOT -> Text("Too hot: lower the input gain, clicks can clip", color = Color.Red)
            LevelAdvice.LOW -> if (status.quiet != true) Text("Very low: raise the gain", color = Color(0xFFFF9800))
            LevelAdvice.GOOD -> Text("Good level", color = Color(0xFF2E7D32))
            null -> {}
        }
        Text("Music should peak around −12 dB, in the marked zone.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Listen", Modifier.weight(1f))
            Switch(library.listen, {
                library.listenWhileRecording(it)
                reopen()
            })
        }
        Text("Plays the input in wired or USB headphones while recording.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Auto-start", Modifier.weight(1f))
            Switch(library.autoStart, {
                library.startAutomatically(it)
                reopen()
            }, enabled = !busy && (!recording || armed))
        }
        Text("Waits for the record: recording starts when the needle drops, with the 10 s before it.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        val album = library.album(id)
        if ((status?.armed != false || readingLabel) && album != null) {
            LabelPhoto(library, album, sideName(album.sides.size.toUInt())) { readingLabel = it }
        }
        if (status?.armed == true && status.noSignal) {
            Text("No signal on this input — check the interface and pair", color = Color(0xFFFF9800))
        } else if (status?.armed == true && !listening) {
            Text("Waiting for the record…")
        }
        status?.takeIf { !it.armed }?.let {
            Text("${duration(it.frames, it.rate)} · ${it.rate} Hz · 24-bit")
            if (library.sampleRate != 0 && it.rate != library.sampleRate.toUInt()) {
                Text("The input has no ${library.sampleRate} Hz: recording at its nearest, ${it.rate} Hz", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (it.dropped > 0u || it.errors > 0u) {
                Text("${it.dropped} frames lost, ${it.errors} errors: this take has gaps", color = Color.Red)
            }
            if (it.quiet) Text("Very low level: is the input set to Phono?", color = Color.Red)
            if (recorder.peaks.isNotEmpty()) LiveTracks(it, recorder.peaks, recorder.drawn)
        }
    }
}

/** The side recorded so far, drawn from `peaks` as of `drawn` frames, with its tracks' cuts, names and analyses. */
@Composable
private fun LiveTracks(status: Status, peaks: List<Float>, drawn: ULong) {
    Waveform(
        peaks,
        status.tracks.drop(1).filter { it.start < drawn }.map { it.start.toFloat() / drawn.toFloat() },
        MaterialTheme.colorScheme.primary,
        Color(0xFFFF9800),
        4f,
        Modifier.fillMaxWidth().height(80.dp).padding(vertical = 8.dp),
    )
    status.tracks.forEachIndexed { i, track ->
        val playing = i == status.tracks.lastIndex && status.recording
        val analysed = listOfNotNull(track.bpm?.let { "%.0f BPM".format(it) }, track.key).joinToString(" · ")
        Row {
            Text(track.title.ifEmpty { "Track ${i + 1}" }, Modifier.weight(1f))
            Text(if (playing) "Playing…" else analysed, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    Text("Cuts and names may still change until the side is stopped.", color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Checklist(done: () -> Unit, hide: () -> Unit) {
    Text("Before the first side", style = MaterialTheme.typography.titleMedium)
    listOf(
        "Clean the record.",
        "Check the stylus: clean, undamaged.",
        "Set the tracking force and anti-skate as the cartridge's maker says.",
        "Check the speed with a strobe or a test tone.",
        "Set the input level: music peaking around −12 dB.",
    ).forEach { Text("• $it") }
    Row {
        TextButton(done) { Text("Done") }
        TextButton(hide) { Text("Don't show again") }
    }
}

/** From −60 to 0 dB, the target zone from −18 to −6 marked. */
@Composable
private fun Meter(name: String, db: Float) {
    Row(Modifier.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.width(20.dp))
        val color = if (db > -3) Color.Red else if (db > -6) Color.Yellow else Color.Green
        val track = MaterialTheme.colorScheme.surfaceVariant
        Canvas(Modifier.weight(1f).height(10.dp)) {
            val x = { db: Float -> size.width * ((db + 60) / 60).coerceIn(0f, 1f) }
            drawRect(track)
            drawRect(Color.Green.copy(alpha = 0.25f), Offset(x(-18f), 0f), Size(x(-6f) - x(-18f), size.height))
            drawRect(color, size = Size(x(db), size.height))
        }
        Text(if (db <= -90) "−∞" else "%.0f".format(db), Modifier.width(40.dp).padding(start = 8.dp))
    }
}
