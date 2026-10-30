package local.rip

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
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
import kotlin.math.log10
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Side
import uniffi.rip_ffi.Status
import uniffi.rip_ffi.sideName

private sealed interface Screen {
    data object Albums : Screen
    data class AlbumScreen(val id: String) : Screen
    data class Record(val id: String) : Screen
    data class SideScreen(val id: String, val index: Int) : Screen
}

@Composable
fun Screens(library: Library) {
    var screen by remember { mutableStateOf<Screen>(Screen.Albums) }
    var recording by remember { mutableStateOf(false) }
    BackHandler(screen != Screen.Albums && !recording) {
        screen = when (val s = screen) {
            is Screen.Record -> Screen.AlbumScreen(s.id)
            is Screen.SideScreen -> Screen.AlbumScreen(s.id)
            else -> Screen.Albums
        }
    }
    when (val s = screen) {
        Screen.Albums -> AlbumsScreen(library) { screen = Screen.AlbumScreen(it) }
        is Screen.AlbumScreen -> AlbumScreen(library, s.id, record = { screen = Screen.Record(s.id) }) { screen = Screen.SideScreen(s.id, it) }
        is Screen.Record -> RecordScreen(library, s.id, onRecording = { recording = it }) { screen = Screen.AlbumScreen(s.id) }
        is Screen.SideScreen -> SideScreen(library, s.id, s.index)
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
private fun Page(title: String, content: @Composable () -> Unit) {
    Scaffold(topBar = { TopAppBar(title = { Text(title) }) }) { padding ->
        Column(Modifier.padding(padding).padding(horizontal = 16.dp).fillMaxSize()) { content() }
    }
}

@Composable
private fun AlbumsScreen(library: Library, open: (String) -> Unit) = Page("Records") {
    Button({ library.create()?.let { open(it.id) } }) { Text("New record") }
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
    val scope = rememberCoroutineScope()
    var exporting by remember { mutableStateOf(false) }
    var exported by remember { mutableStateOf<Int?>(null) }
    Page(album.title.ifEmpty { "Untitled" }) {
        OutlinedTextField(album.artist, { library.save(album.copy(artist = it)) }, Modifier.fillMaxWidth(), label = { Text("Artist") })
        OutlinedTextField(album.title, { library.save(album.copy(title = it)) }, Modifier.fillMaxWidth(), label = { Text("Title") })
        OutlinedTextField(album.year, { library.save(album.copy(year = it)) }, Modifier.fillMaxWidth(), label = { Text("Year") })
        Spacer(Modifier.height(16.dp))
        album.sides.forEachIndexed { index, side ->
            Row(Modifier.fillMaxWidth().clickable { openSide(index) }.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Side ${sideName(index.toUInt())}", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                Text("${side.tracks.size} tracks · ${duration(side.frames, side.rate)}")
                TextButton({ library.change { it.deleteSide(id, index.toUInt()) } }) { Text("Delete") }
            }
            HorizontalDivider()
        }
        Spacer(Modifier.height(16.dp))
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
            ) { Text(if (exporting) "Exporting…" else "Export FLAC") }
        }
        if (exporting) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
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
private fun RecordScreen(library: Library, id: String, onRecording: (Boolean) -> Unit, done: () -> Unit) {
    val context = LocalContext.current
    val inputs = remember { library.run { library.ripper.inputs() } ?: emptyList() }
    var input by remember { mutableStateOf<String?>(null) }
    var recording by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<Status?>(null) }
    var left by remember { mutableFloatStateOf(-90f) }
    var right by remember { mutableFloatStateOf(-90f) }

    fun start() = library.run {
        library.ripper.start(id, input)
        recording = true
        onRecording(true)
    }

    fun stop() {
        recording = false
        onRecording(false)
        library.change { it.stop() }
        done()
    }

    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) start() else library.error = "Rip may not use the microphone: allow it in Settings."
    }

    LaunchedEffect(recording) {
        while (recording) {
            val s = library.ripper.status()
            status = s
            left = max(left - 1.5f, db(s.peakLeft))
            right = max(right - 1.5f, db(s.peakRight))
            if (!s.recording) stop()
            delay(50)
        }
    }

    Page("Record side") {
        Text("Input", style = MaterialTheme.typography.titleMedium)
        Row(verticalAlignment = Alignment.CenterVertically) {
            RadioButton(input == null, { input = null }, enabled = !recording)
            Text("Default")
        }
        inputs.forEach {
            Row(verticalAlignment = Alignment.CenterVertically) {
                RadioButton(input == it.id, { input = it.id }, enabled = !recording)
                Text("${it.name} (${it.channels} ch)")
            }
        }
        Spacer(Modifier.height(16.dp))
        Meter("L", left)
        Meter("R", right)
        Text("Keep the loudest passages under −1 dB.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        status?.let {
            Text("${duration(it.frames, it.rate)} · ${it.rate} Hz · 24-bit")
            if (it.dropped > 0u || it.errors > 0u) {
                Text("${it.dropped} frames lost, ${it.errors} errors: this take has gaps", color = Color.Red)
            }
        }
        Spacer(Modifier.height(16.dp))
        Button({
            when {
                recording -> stop()
                ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED -> start()
                else -> permission.launch(Manifest.permission.RECORD_AUDIO)
            }
        }) { Text(if (recording) "Stop" else "Record") }
    }
}

private fun db(peak: Float) = 20 * log10(max(peak, 1e-5f))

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
private fun SideScreen(library: Library, id: String, index: Int) {
    val album = library.album(id) ?: return
    val side = album.sides.getOrNull(index) ?: return
    val overview = remember(id, index) { library.run { library.ripper.overview(id, index.toUInt(), 600u) } ?: emptyList() }
    var count by remember(side.tracks.size) { mutableIntStateOf(side.tracks.size) }
    Page("Side ${sideName(index.toUInt())}") {
        Waveform(overview, side) { frame -> library.change { it.splitAt(id, index.toUInt(), frame) } }
        Text("Tap the waveform to cut a track there.", color = MaterialTheme.colorScheme.onSurfaceVariant)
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
                    OutlinedTextField(
                        track.title,
                        { title -> library.save(album.withTitle(index, number, title)) },
                        Modifier.weight(1f),
                        label = { Text("Title") },
                    )
                    Text(duration(track.end - track.start, side.rate), Modifier.padding(horizontal = 8.dp))
                    if (number + 1 < side.tracks.size) {
                        TextButton({ library.change { it.mergeWithNext(id, index.toUInt(), number.toUInt()) } }) { Text("Join") }
                    }
                }
            }
        }
    }
}

private fun Album.withTitle(side: Int, track: Int, title: String) = copy(
    sides = sides.mapIndexed { s, it ->
        if (s != side) it else it.copy(tracks = it.tracks.mapIndexed { t, tr -> if (t == track) tr.copy(title = title) else tr })
    },
)

@Composable
private fun Waveform(overview: List<Float>, side: Side, split: (ULong) -> Unit) {
    val bars = MaterialTheme.colorScheme.primary
    Canvas(
        Modifier.fillMaxWidth().height(120.dp).pointerInput(side) {
            detectTapGestures { offset -> split((offset.x / size.width * side.frames.toDouble()).toULong()) }
        },
    ) {
        val step = size.width / max(overview.size, 1)
        overview.forEachIndexed { i, peak ->
            val height = peak * size.height
            drawRect(bars, Offset(i * step, (size.height - height) / 2), Size(max(step, 1f), height))
        }
        side.tracks.forEach {
            val x = (it.start.toDouble() / max(side.frames.toDouble(), 1.0) * size.width).toFloat()
            drawRect(Color.Red, Offset(x, 0f), Size(3f, size.height))
        }
    }
}
