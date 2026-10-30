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
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Format
import uniffi.rip_ffi.Input
import uniffi.rip_ffi.Playhead
import uniffi.rip_ffi.Side
import uniffi.rip_ffi.Status
import uniffi.rip_ffi.inputPairs
import uniffi.rip_ffi.phonoInput
import uniffi.rip_ffi.sideName

private sealed interface Screen {
    data object Albums : Screen
    data class AlbumScreen(val id: String) : Screen
    data class Record(val id: String) : Screen
    data class SideScreen(val id: String, val index: Int) : Screen
    data class Identify(val id: String) : Screen
    data class SoundMatch(val id: String, val side: Int, val track: Int) : Screen
    data object Settings : Screen
}

@Composable
fun Screens(library: Library) {
    var screen by remember { mutableStateOf<Screen>(Screen.Albums) }
    BackHandler(screen != Screen.Albums) {
        screen = when (val s = screen) {
            is Screen.Record -> Screen.AlbumScreen(s.id)
            is Screen.SideScreen -> Screen.AlbumScreen(s.id)
            is Screen.Identify -> Screen.AlbumScreen(s.id)
            is Screen.SoundMatch -> Screen.SideScreen(s.id, s.side)
            else -> Screen.Albums
        }
    }
    when (val s = screen) {
        Screen.Albums -> AlbumsScreen(library, settings = { screen = Screen.Settings }) { screen = Screen.AlbumScreen(it) }
        is Screen.AlbumScreen -> AlbumScreen(
            library,
            s.id,
            record = { screen = Screen.Record(s.id) },
            identify = { screen = Screen.Identify(s.id) },
        ) { screen = Screen.SideScreen(s.id, it) }
        is Screen.Record -> RecordScreen(library, s.id) { screen = Screen.AlbumScreen(s.id) }
        is Screen.SideScreen -> SideScreen(library, s.id, s.index) { screen = Screen.SoundMatch(s.id, s.index, it) }
        is Screen.Identify -> IdentifyScreen(library, s.id) { screen = Screen.AlbumScreen(s.id) }
        is Screen.SoundMatch -> SoundMatchScreen(library, s.id, s.side, s.track) { screen = Screen.SideScreen(s.id, s.side) }
        Screen.Settings -> SettingsScreen(library)
    }
    library.error?.let {
        AlertDialog(
            onDismissRequest = { library.error = null },
            confirmButton = { TextButton({ library.error = null }) { Text("OK") } },
            title = { Text("Error") },
            text = { Text(it) },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Page(title: String, content: @Composable () -> Unit) {
    Scaffold(topBar = { TopAppBar(title = { Text(title) }) }) { padding ->
        Column(Modifier.padding(padding).padding(horizontal = 16.dp).fillMaxSize()) { content() }
    }
}

@Composable
private fun AlbumsScreen(library: Library, settings: () -> Unit, open: (String) -> Unit) = Page("Records") {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button({ library.create()?.let { open(it.id) } }) { Text("New record") }
        OutlinedButton(settings) { Text("Settings") }
    }
    LazyColumn {
        items(library.albums, key = { it.id }) { album ->
            Column(Modifier.fillMaxWidth().clickable { open(album.id) }.padding(vertical = 12.dp)) {
                Text(album.title.ifEmpty { "Untitled" }, style = MaterialTheme.typography.titleMedium)
                Text(album.artist.ifEmpty { "Unknown artist" }, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            HorizontalDivider()
        }
    }
}

@Composable
private fun AlbumScreen(library: Library, id: String, record: () -> Unit, identify: () -> Unit, openSide: (Int) -> Unit) {
    val album = library.album(id) ?: return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var exporting by remember { mutableStateOf(false) }
    var exported by remember { mutableStateOf<Int?>(null) }
    var analysing by remember { mutableStateOf(false) }
    var confirmingSubmission by remember { mutableStateOf(false) }
    var submitting by remember { mutableStateOf(false) }
    var submitted by remember { mutableStateOf<Int?>(null) }
    var confirmingSeed by remember { mutableStateOf(false) }
    Page(album.title.ifEmpty { "Untitled" }) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            library.cover(album)?.let { cover ->
                // Applying another release rewrites the same file.
                Picture(album.discogsId ?: album.musicbrainzId, Modifier.size(160.dp)) { BitmapFactory.decodeFile(cover.path) }
            }
            OutlinedTextField(album.artist, { a -> library.change { it.setDetails(id, a, album.title, album.year) } }, Modifier.fillMaxWidth(), label = { Text("Artist") })
            OutlinedTextField(album.title, { t -> library.change { it.setDetails(id, album.artist, t, album.year) } }, Modifier.fillMaxWidth(), label = { Text("Title") })
            OutlinedTextField(album.year, { y -> library.change { it.setDetails(id, album.artist, album.title, y) } }, Modifier.fillMaxWidth(), label = { Text("Year") })
            OutlinedButton(identify) { Text("Identify") }
            Spacer(Modifier.height(16.dp))
            album.sides.forEachIndexed { index, side ->
                Row(Modifier.fillMaxWidth().clickable { openSide(index) }.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Side ${sideName(index.toUInt())}", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                    Text("${side.tracks.size} tracks · ${duration(side.frames, side.rate)}")
                    TextButton({ library.change { it.deleteSide(id, index.toUInt()) } }) { Text("Delete") }
                }
                speedWarning(side, index)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                HorizontalDivider()
            }
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(Format.FLAC to "FLAC", Format.ALAC to "ALAC").forEach { (format, label) ->
                    FilterChip(album.format == format, { library.change { it.setFormat(id, format) } }, { Text(label) })
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(record) { Text("Record side ${sideName(album.sides.size.toUInt())}") }
                OutlinedButton(
                    {
                        exporting = true
                        scope.launch {
                            exported = withContext(Dispatchers.IO) { library.run { library.export(id) } }
                            exporting = false
                        }
                    },
                    enabled = !exporting && album.sides.isNotEmpty(),
                ) { Text(if (exporting) "Exporting…" else "Export ${if (album.format == Format.FLAC) "FLAC" else "ALAC"}") }
            }
            if (exporting) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
            Spacer(Modifier.height(16.dp))
            OutlinedButton(
                {
                    analysing = true
                    scope.launch {
                        library.changeInBackground { it.analyse(id) }
                        analysing = false
                    }
                },
                enabled = !analysing && album.sides.isNotEmpty(),
            ) { Text(if (analysing) "Analysing…" else "Analyse") }
            Text("Measures each track's tempo and key, and checks each side's speed.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (analysing) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
            Spacer(Modifier.height(16.dp))
            Text("Sound", style = MaterialTheme.typography.titleMedium)
            SoundControls(album.sound) { sound -> library.change { it.setSound(id, null, sound) } }
            Spacer(Modifier.height(16.dp))
            Text("Contribute", style = MaterialTheme.typography.titleMedium)
            OutlinedButton(
                { confirmingSubmission = true },
                enabled = !submitting && album.sides.any { side -> side.tracks.any { it.musicbrainzRecording != null } },
            ) { Text(if (submitting) "Sending…" else "Send fingerprints to AcoustID") }
            if (album.musicbrainzId == null) OutlinedButton({ confirmingSeed = true }) { Text("Add to MusicBrainz") }
        }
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
    exported?.let {
        AlertDialog(
            onDismissRequest = { exported = null },
            confirmButton = { TextButton({ exported = null }) { Text("OK") } },
            title = { Text("Exported") },
            text = { Text("$it tracks into Music/Rip") },
        )
    }
}

@Composable
private fun RecordScreen(library: Library, id: String, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val inputs = remember { library.run { library.ripper.inputs() } ?: emptyList() }
    var input by remember { mutableStateOf<Input?>(null) }
    val pairs = input?.let { inputPairs(it.name, it.channels) } ?: emptyList()
    var pair by remember { mutableIntStateOf(0) }
    // Each interface's pair last recorded, by its name.
    val pairChoices = remember { context.getSharedPreferences("pairs", Context.MODE_PRIVATE) }
    var recording by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<Status?>(null) }
    // Leaving while stopping would drop the album the stop returns.
    BackHandler(recording || busy) {}

    fun choose(chosen: Input?) {
        input = chosen
        pair = chosen?.let { pairChoices.getInt(it.name, 0).coerceAtMost(inputPairs(it.name, it.channels).size - 1) } ?: 0
        if (chosen != null && phonoInput(chosen.name, 0u) != null) Traktor.askPermission(context)
    }

    fun start() {
        busy = true
        RecordingService.start(context)
        scope.launch {
            recording = library.background {
                input?.let { input -> phonoInput(input.name, pair.toUShort())?.let { Traktor.setPhono(context, pair) } }
                it.start(id, input?.id, pair.toUShort())
            } != null
            if (!recording) RecordingService.stop(context)
            busy = false
        }
    }

    fun stop() {
        recording = false
        busy = true
        scope.launch {
            library.changeInBackground { it.stop() }
            RecordingService.stop(context)
            done()
        }
    }

    fun granted(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    // Recording goes on without the notification, which only shows the foreground service.
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (granted(Manifest.permission.RECORD_AUDIO)) start() else library.error = "Rip may not use the microphone: allow it in Settings."
    }

    LaunchedEffect(recording) {
        while (recording) {
            val s = library.ripper.status()
            status = s
            if (!s.recording) stop()
            delay(50)
        }
    }

    Page("Record side") {
        Text("Input", style = MaterialTheme.typography.titleMedium)
        Row(verticalAlignment = Alignment.CenterVertically) {
            RadioButton(input == null, { choose(null) }, enabled = !recording)
            Text("Default")
        }
        inputs.forEach {
            Row(verticalAlignment = Alignment.CenterVertically) {
                RadioButton(input == it, { choose(it) }, enabled = !recording)
                Text("${it.name} (${it.channels} ch)")
            }
        }
        if (pairs.size > 1) {
            Spacer(Modifier.height(16.dp))
            Text("Channels", style = MaterialTheme.typography.titleMedium)
            pairs.forEachIndexed { i, name ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(pair == i, {
                        pair = i
                        pairChoices.edit().putInt(input!!.name, i).apply()
                    }, enabled = !recording)
                    Text(name)
                }
            }
        }
        Spacer(Modifier.height(16.dp))
        Meter("L", status?.leftDb ?: -90f)
        Meter("R", status?.rightDb ?: -90f)
        Text("Keep the loudest passages under −1 dB.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        status?.let {
            Text("${duration(it.frames, it.rate)} · ${it.rate} Hz · 24-bit")
            if (it.dropped > 0u || it.errors > 0u) {
                Text("${it.dropped} frames lost, ${it.errors} errors: this take has gaps", color = Color.Red)
            }
            if (it.quiet) Text("Very low level: is the input set to Phono?", color = Color.Red)
        }
        Spacer(Modifier.height(16.dp))
        Button(enabled = !busy, onClick = {
            val needed = listOfNotNull(
                Manifest.permission.RECORD_AUDIO,
                Manifest.permission.POST_NOTIFICATIONS.takeIf { Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU },
            ).filterNot(::granted)
            when {
                recording -> stop()
                needed.isEmpty() -> start()
                else -> permissions.launch(needed.toTypedArray())
            }
        }) { Text(if (recording) "Stop" else "Record") }
    }
}

@Composable
private fun Meter(name: String, db: Float) {
    Row(Modifier.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.width(20.dp))
        val color = if (db > -1) Color.Red else if (db > -6) Color.Yellow else Color.Green
        val track = MaterialTheme.colorScheme.surfaceVariant
        Canvas(Modifier.weight(1f).height(10.dp)) {
            drawRect(track)
            drawRect(color, size = Size(size.width * ((db + 60) / 60).coerceIn(0f, 1f), size.height))
        }
        Text(if (db <= -90) "−∞" else "%.0f".format(db), Modifier.width(40.dp).padding(start = 8.dp))
    }
}

@Composable
private fun SideScreen(library: Library, id: String, index: Int, identify: (Int) -> Unit) {
    val album = library.album(id) ?: return
    val side = album.sides.getOrNull(index) ?: return
    var overview by remember(id, index) { mutableStateOf(emptyList<Float>()) }
    LaunchedEffect(id, index) { overview = library.background { it.overview(id, index.toUInt(), 600u) } ?: emptyList() }
    var count by remember(side.tracks.size) { mutableIntStateOf(side.tracks.size) }
    var playhead by remember { mutableStateOf<Playhead?>(null) }
    var processed by remember { mutableStateOf(true) }
    var soundOf by remember { mutableStateOf<Int?>(null) }
    val playing = playhead?.playing == true
    fun play(from: ULong) {
        library.run { library.ripper.play(id, index.toUInt(), from, processed) }
        playhead = library.ripper.position()
    }
    LaunchedEffect(playing) {
        while (playing) {
            delay(50)
            playhead = library.ripper.position()
        }
    }
    DisposableEffect(id, index) { onDispose { library.run { library.ripper.stopPlayback() } } }
    Page("Side ${sideName(index.toUInt())}") {
        Waveform(
            overview,
            side,
            playhead,
            play = { cut -> play(cut - minOf(cut, 3uL * side.rate)) },
        ) { frame -> library.change { it.splitAt(id, index.toUInt(), frame) } }
        Text("Tap the waveform to cut a track there, a cut to play from just before it.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({
                if (playing) {
                    library.run { library.ripper.pause() }
                    playhead = library.ripper.position()
                } else {
                    play(playhead?.frame?.takeIf { it < side.frames } ?: 0uL)
                }
            }) { Text(if (playing) "Pause" else "Play") }
            listOf(false to "Raw", true to "Processed").forEach { (mode, label) ->
                FilterChip(processed == mode, {
                    processed = mode
                    playhead?.takeIf { it.playing }?.let { play(it.frame) }
                }, { Text(label) })
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton({ count = max(1, count - 1) }) { Text("−") }
            Text("$count tracks")
            TextButton({ count += 1 }) { Text("+") }
            OutlinedButton({ library.change { it.resplit(id, index.toUInt(), count.toUInt()) } }) { Text("Split") }
            OutlinedButton({ library.change { it.resplit(id, index.toUInt(), null) } }) { Text("At silences") }
        }
        LazyColumn {
            itemsIndexed(side.tracks) { number, track ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("${sideName(index.toUInt())}${number + 1}", Modifier.width(36.dp))
                    Column(Modifier.weight(1f)) {
                        OutlinedTextField(
                            track.title,
                            { title -> library.change { it.setTrackTitle(id, index.toUInt(), number.toUInt(), title) } },
                            Modifier.fillMaxWidth(),
                            label = { Text("Title") },
                        )
                        listOfNotNull(track.bpm?.let { "${Math.round(it)} BPM" }, track.key).takeIf { it.isNotEmpty() }?.let {
                            Text(it.joinToString(" · "), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Text(duration(track.end - track.start, side.rate), Modifier.padding(horizontal = 8.dp))
                    TextButton({ soundOf = number }) { Text(if (track.sound == null) "Sound" else "Sound •") }
                    TextButton({ identify(number) }) { Text("Identify") }
                    if (number + 1 < side.tracks.size) {
                        TextButton({ library.change { it.mergeWithNext(id, index.toUInt(), number.toUInt()) } }) { Text("Join") }
                    }
                }
            }
        }
    }
    soundOf?.let { TrackSoundDialog(library, id, index, it) { soundOf = null } }
}

@Composable
private fun Waveform(overview: List<Float>, side: Side, playhead: Playhead?, play: (ULong) -> Unit, split: (ULong) -> Unit) {
    val bars = MaterialTheme.colorScheme.primary
    val head = MaterialTheme.colorScheme.onSurface
    val frames = max(side.frames.toDouble(), 1.0)
    Canvas(
        Modifier.fillMaxWidth().height(120.dp).pointerInput(side) {
            val reach = 12.dp.toPx()
            detectTapGestures { offset ->
                val cut = side.tracks.map { it.start }.firstOrNull { kotlin.math.abs(it.toDouble() / frames * size.width - offset.x) < reach }
                if (cut != null) play(cut) else split((offset.x / size.width * side.frames.toDouble()).toULong())
            }
        },
    ) {
        val step = size.width / max(overview.size, 1)
        overview.forEachIndexed { i, peak ->
            val height = peak * size.height
            drawRect(bars, Offset(i * step, (size.height - height) / 2), Size(max(step, 1f), height))
        }
        side.tracks.forEach {
            drawRect(Color.Red, Offset((it.start.toDouble() / frames * size.width).toFloat(), 0f), Size(3f, size.height))
        }
        playhead?.let {
            drawRect(head, Offset((it.frame.toDouble() / frames * size.width).toFloat(), 0f), Size(4f, size.height))
        }
    }
}
