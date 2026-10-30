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
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.ExportProgress
import uniffi.rip_ffi.Format
import uniffi.rip_ffi.Input
import uniffi.rip_ffi.LevelAdvice
import uniffi.rip_ffi.Status
import uniffi.rip_ffi.StopReason
import uniffi.rip_ffi.defaultPair
import uniffi.rip_ffi.inputPairs
import uniffi.rip_ffi.phonoInput
import uniffi.rip_ffi.sideName

private sealed interface Screen {
    data object Albums : Screen
    data class AlbumScreen(val id: String) : Screen
    data class Record(val id: String) : Screen
    data class SideScreen(val id: String, val index: Int) : Screen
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
        ) { screen = Screen.SideScreen(s.id, it) }
        is Screen.Record -> RecordScreen(library, s.id) { screen = Screen.AlbumScreen(s.id) }
        is Screen.SideScreen -> SideScreen(library, s.id, s.index) { screen = Screen.SoundMatch(s.id, s.index, it) }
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
    library.notice?.let {
        AlertDialog(
            onDismissRequest = { library.notice = null },
            confirmButton = { TextButton({ library.notice = null }) { Text("OK") } },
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
private fun AlbumScreen(library: Library, id: String, record: () -> Unit, openSide: (Int) -> Unit) {
    val album = library.album(id) ?: return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var exporting by remember { mutableStateOf(false) }
    var exported by remember { mutableStateOf<Int?>(null) }
    var progress by remember { mutableStateOf<ExportProgress?>(null) }
    LaunchedEffect(exporting) {
        progress = null
        while (exporting) {
            delay(250)
            progress = library.ripper.exportProgress()
        }
    }
    var analysing by remember { mutableStateOf(false) }
    var confirmingSubmission by remember { mutableStateOf(false) }
    var submitting by remember { mutableStateOf(false) }
    var submitted by remember { mutableStateOf<Int?>(null) }
    var confirmingSeed by remember { mutableStateOf(false) }
    Page(album.title.ifEmpty { "Untitled" }) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            library.cover(album)?.let { cover ->
                // Applying another release rewrites the same file.
                Picture(listOf(album.cover, album.discogsId ?: album.musicbrainzId), Modifier.size(160.dp)) { BitmapFactory.decodeFile(cover.path) }
            }
            AlbumDetails(library, album)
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
            if (exporting) {
                val names = album.sides.flatMapIndexed { s, side ->
                    side.tracks.mapIndexed { t, track -> "${sideName(s.toUInt())}${t + 1} ${track.title}" }
                }
                progress?.let { progress ->
                    progress.tracks.zip(names).forEach { (done, name) ->
                        Text(name, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall)
                        LinearProgressIndicator({ done }, Modifier.fillMaxWidth())
                    }
                    progress.secondsLeft?.let { Text("About ${duration(it.toULong(), 1u)} left", style = MaterialTheme.typography.bodySmall) }
                } ?: LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
            }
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
            text = { Text("$it tracks into ${library.exportsName}") },
        )
    }
}

@Composable
private fun RecordScreen(library: Library, id: String, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val inputs = remember { library.run { library.ripper.inputs() } ?: emptyList() }
    // The input last chosen, by its name, opened again when present; each interface's pair last recorded, those chosen
    // under the Audio 6's former names dropped.
    val inputChoice = remember { context.getSharedPreferences("input", Context.MODE_PRIVATE) }
    val pairChoices = remember { context.getSharedPreferences("inputPairs", Context.MODE_PRIVATE) }
    fun pairOf(chosen: Input?) = chosen?.let { pairChoices.getInt(it.name, defaultPair(it.name).toInt()).coerceAtMost(inputPairs(it.name, it.channels).size - 1) } ?: 0
    var input by remember { mutableStateOf(inputs.firstOrNull { it.name == inputChoice.getString("name", null) }) }
    val pairs = input?.let { inputPairs(it.name, it.channels) } ?: emptyList()
    var pair by remember { mutableIntStateOf(pairOf(input)) }
    var recording by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<Status?>(null) }
    // The side being recorded, and its peaks as of `drawn` frames.
    var side by remember { mutableIntStateOf(0) }
    var peaks by remember { mutableStateOf(emptyList<Float>()) }
    var drawn by remember { mutableStateOf(0uL) }
    var readingLabel by remember { mutableStateOf(false) }
    // The input is open only to be listened to and metered: Record starts its take.
    var listening by remember { mutableStateOf(false) }
    var listenOnly by remember { mutableStateOf(false) }
    val checklistPrefs = remember { context.getSharedPreferences("checklist", Context.MODE_PRIVATE) }
    var checklistShown by remember { mutableStateOf(!checklistPrefs.getBoolean("hidden", false)) }

    fun start(listen: Boolean = false) {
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
            if (!recording) RecordingService.stop(context)
            busy = false
        }
    }

    fun stop(reason: StopReason? = null) {
        recording = false
        busy = true
        scope.launch {
            library.changeInBackground { it.stop() }
            RecordingService.stop(context)
            // The new side is then named and cut after the sleeve's tracklist.
            if (library.album(id)?.photos?.any { it.lines.isNotEmpty() } == true) library.readSleeve(id)
            when (reason) {
                StopReason.SILENCE -> library.notice = "Stopped after ${library.stopAfterSilence} s of silence"
                StopReason.LOCKED_GROOVE -> library.notice = "Stopped at the run-out groove"
                null -> {}
            }
            done()
        }
    }

    // Armed: nothing is taken yet.
    val armed = recording && status?.armed == true

    // Closes the input of an armed recording, which made no side.
    fun closeArmed(then: () -> Unit) {
        recording = false
        listening = false
        busy = true
        scope.launch {
            library.background { it.disarm() }
            RecordingService.stop(context)
            status = null
            busy = false
            then()
        }
    }

    // Leaving while stopping would drop the album the stop returns; leaving while armed closes the input.
    BackHandler(recording || busy) { if (armed && !busy) closeArmed(done) }

    fun choose(chosen: Input?) {
        input = chosen
        pair = pairOf(chosen)
        inputChoice.edit().putString("name", chosen?.name).apply()
        if (chosen != null && phonoInput(chosen.name, 1u) != null) Traktor.askPermission(context)
    }

    fun granted(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    // Recording goes on without the notification, which only shows the foreground service.
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (granted(Manifest.permission.RECORD_AUDIO)) start(listenOnly) else library.error = "Rip may not use the microphone: allow it in Settings."
    }

    fun record(listen: Boolean = false) {
        listenOnly = listen
        val needed = listOfNotNull(
            Manifest.permission.RECORD_AUDIO,
            Manifest.permission.POST_NOTIFICATIONS.takeIf { Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU },
        ).filterNot(::granted)
        if (needed.isEmpty()) start(listen) else permissions.launch(needed.toTypedArray())
    }

    // Opens the input as soon as the screen is: armed with Auto-start, else only listened to with Listen.
    fun open() {
        if (library.autoStart) record() else if (library.listen) record(listen = true)
    }

    // Opens the input again on the input, pair and settings chosen, while nothing was taken yet.
    fun reopen() {
        if (busy || (recording && !armed)) return
        if (armed) closeArmed(::open) else open()
    }

    LaunchedEffect(library.autoStart, library.listen, input, pair) { reopen() }

    LaunchedEffect(recording) {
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

    Page("Record side") {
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
                Row(verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(pair == i, {
                        pair = i
                        pairChoices.edit().putInt(input!!.name, i).apply()
                    }, enabled = !busy && (!recording || armed))
                    Text(name)
                }
            }
        }
        Spacer(Modifier.height(16.dp))
        Meter("L", status?.leftDb ?: -90f)
        Meter("R", status?.rightDb ?: -90f)
        when (status?.levelAdvice) {
            LevelAdvice.HOT -> Text("Too hot: lower the input gain, clicks can clip", color = Color.Red)
            LevelAdvice.LOW -> if (status?.quiet != true) Text("Very low: raise the gain", color = Color(0xFFFF9800))
            LevelAdvice.GOOD -> Text("Good level", color = Color(0xFF2E7D32))
            null -> {}
        }
        Text("Music should peak around −12 dB, in the marked zone.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Listen", Modifier.weight(1f))
            Switch(library.listen, library::listenWhileRecording)
        }
        Text("Plays the input in wired or USB headphones while recording.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Auto-start", Modifier.weight(1f))
            Switch(library.autoStart, library::startAutomatically, enabled = !busy && (!recording || armed))
        }
        Text("Waits for the record: recording starts when the needle drops, with the 10 s before it.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        val album = library.album(id)
        if ((status?.armed != false || readingLabel) && album != null) {
            LabelPhoto(library, album, sideName(album.sides.size.toUInt())) { readingLabel = it }
        }
        if (status?.armed == true && status?.noSignal == true) {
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
            if (peaks.isNotEmpty()) LiveTracks(it, peaks, drawn)
        }
        Spacer(Modifier.height(16.dp))
        val stops = recording && !listening && !armed
        Button(enabled = !busy && !(readingLabel && !recording), onClick = {
            when {
                stops -> stop()
                recording -> {
                    library.ripper.begin()
                    listening = false
                }
                else -> record()
            }
        }) { Text(if (stops) "Stop" else if (armed && !listening) "Record now" else "Record") }
    }
}

/** The side recorded so far, drawn from `peaks` as of `drawn` frames, with its tracks' cuts, names and analyses. */
@Composable
private fun LiveTracks(status: Status, peaks: List<Float>, drawn: ULong) {
    val accent = MaterialTheme.colorScheme.primary
    Canvas(Modifier.fillMaxWidth().height(80.dp).padding(vertical = 8.dp)) {
        val step = size.width / peaks.size
        peaks.forEachIndexed { i, peak ->
            val height = maxOf(peak * size.height, 1f)
            drawRect(accent, Offset(i * step, (size.height - height) / 2), Size(maxOf(step - 0.5f, 0.5f), height))
        }
        status.tracks.drop(1).filter { it.start < drawn }.forEach {
            drawRect(Color(0xFFFF9800), Offset(size.width * it.start.toFloat() / drawn.toFloat() - 2f, 0f), Size(4f, size.height))
        }
    }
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
