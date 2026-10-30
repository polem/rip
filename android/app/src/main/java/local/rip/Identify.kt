package local.rip

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.TextButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import java.io.File
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Candidate
import uniffi.rip_ffi.Field
import uniffi.rip_ffi.Line
import uniffi.rip_ffi.Photo
import uniffi.rip_ffi.photoSuggestions
import uniffi.rip_ffi.Source

/**
 * The album's details, each with what its photos show and, as it is typed, what the catalogues know, to tap in; photos
 * of the sleeve and labels fill them, then the releases they match are searched.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AlbumDetails(library: Library, album: Album) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reading by remember { mutableIntStateOf(0) }
    var searching by remember { mutableStateOf(false) }
    var candidates by remember { mutableStateOf<List<Candidate>?>(null) }
    var undoable by remember { mutableStateOf(false) }
    var photo by remember { mutableStateOf<Uri?>(null) }
    var runoutPhoto by remember { mutableStateOf<Uri?>(null) }

    fun search() {
        searching = true
        scope.launch {
            candidates = library.background { it.searchAlbum(album.id) }
            searching = false
        }
    }

    fun read(uri: Uri) {
        reading++
        scope.launch {
            library.background { recognise(context, uri) }?.let { read -> library.change { it.applyPhotos(album.id, listOf(read)) } }
            if (--reading == 0 && library.sources.isNotEmpty()) search()
        }
    }

    fun readRunout(uri: Uri) {
        reading++
        scope.launch {
            library.background { recognise(context, uri) }?.let { read -> library.change { it.applyRunout(album.id, read) } }
            reading--
        }
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { it.forEach(::read) }
    val take = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken -> photo?.takeIf { taken }?.let(::read) }
    val takeRunout = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken -> runoutPhoto?.takeIf { taken }?.let(::readRunout) }

    DetailField(library, album, Field.ARTIST, "Artist")
    DetailField(library, album, Field.TITLE, "Title")
    DetailField(library, album, Field.YEAR, "Year")
    DetailField(library, album, Field.LABEL, "Label")
    DetailField(library, album, Field.CATALOGUE_NUMBER, "Catalogue number")
    DetailField(library, album, Field.BARCODE, "Barcode")
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton({ pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, enabled = reading == 0) {
            Text(if (reading > 0) "Reading…" else "Read photos")
        }
        OutlinedButton({
            val file = File(context.cacheDir, "${System.currentTimeMillis()}.jpg")
            photo = FileProvider.getUriForFile(context, "local.rip.photos", file).also(take::launch)
        }) { Text("Take a photo") }
    }
    if (album.runout.isNotEmpty()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Runout", style = MaterialTheme.typography.labelMedium)
                Text(album.runout.joinToString("\n"), style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
            TextButton({ library.change { it.clearRunout(album.id) } }) { Text("Clear") }
        }
    }
    OutlinedButton({
        val file = File(context.cacheDir, "${System.currentTimeMillis()}.jpg")
        runoutPhoto = FileProvider.getUriForFile(context, "local.rip.photos", file).also(takeRunout::launch)
    }, enabled = reading == 0) { Text("Photograph the runout") }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (library.sources.isNotEmpty()) OutlinedButton(::search, enabled = !searching) { Text(if (searching) "Searching…" else "Search releases") }
        if (undoable) {
            TextButton({
                undoable = false
                library.change { it.undoRelease(album.id) }
            }) { Text("Undo release") }
        }
    }
    candidates?.let {
        ModalBottomSheet({ candidates = null }) {
            Column(Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState())) {
                Candidates(library, album.id, it) {
                    candidates = null
                    undoable = true
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DetailField(library: Library, album: Album, field: Field, label: String) {
    val value = album.value(field)
    var typed by remember { mutableStateOf<String?>(null) }
    var online by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(typed) {
        online = emptyList()
        val typed = typed?.takeIf { it.isNotEmpty() && library.sources.isNotEmpty() } ?: return@LaunchedEffect
        delay(400)
        online = withContext(Dispatchers.IO) { runCatching { library.ripper.suggest(field, typed) }.getOrDefault(emptyList()) }
    }
    fun set(value: String) = library.change { it.setField(album.id, field, value) }
    OutlinedTextField(value, {
        set(it)
        typed = it
    }, Modifier.fillMaxWidth(), label = { Text(label) }, singleLine = true)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        (online + photoSuggestions(album.photos, field)).distinct().filter { it != value }.forEach { chip ->
            SuggestionChip({
                online = emptyList()
                set(chip)
            }, { Text(chip) })
        }
    }
}

private fun Album.value(field: Field) = when (field) {
    Field.ARTIST -> artist
    Field.TITLE -> title
    Field.YEAR -> year
    Field.LABEL -> label
    Field.CATALOGUE_NUMBER -> catalogueNumber
    Field.BARCODE -> barcode
}

/** The photo's text, line by line with each one's height, and its EAN and UPC barcodes. Blocks. */
private fun recognise(context: Context, photo: Uri): Photo {
    val image = InputImage.fromFilePath(context, photo)
    val text = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS).use { Tasks.await(it.process(image)) }
    val formats = BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_EAN_13, Barcode.FORMAT_UPC_A, Barcode.FORMAT_UPC_E).build()
    val barcodes = BarcodeScanning.getClient(formats).use { Tasks.await(it.process(image)) }
    // Boxes are upright, as the image is once rotated.
    val height = if (image.rotationDegrees % 180 == 0) image.height else image.width
    val lines = text.textBlocks.flatMap { it.lines }.map { Line(it.text, (it.boundingBox?.height() ?: 0).toFloat() / height) }
    return Photo(lines, barcodes.mapNotNull { it.rawValue })
}

/** The releases holding a track, found by its sound. */
@Composable
fun SoundMatchScreen(library: Library, id: String, side: Int, track: Int, done: () -> Unit) {
    var candidates by remember { mutableStateOf<List<Candidate>?>(null) }
    LaunchedEffect(id, side, track) {
        candidates = library.background { it.identifyBySound(id, side.toUInt(), track.toUInt()) } ?: return@LaunchedEffect done()
    }
    Page("Identify by sound") {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            candidates?.let { Candidates(library, id, it, done) } ?: LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
}

/** Releases found, best match first and highlighted: picking one names the album and its tracks after it. */
@Composable
fun Candidates(library: Library, id: String, candidates: List<Candidate>, applied: () -> Unit) {
    val scope = rememberCoroutineScope()
    var applying by remember { mutableStateOf(false) }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Text(if (applying) "Applying…" else "Releases", style = MaterialTheme.typography.titleMedium)
    if (candidates.isEmpty()) Text("Nothing found", color = secondary)
    candidates.forEachIndexed { index, candidate ->
        val best = index == 0 && candidate.score > 0u
        Row(
            Modifier.fillMaxWidth().background(if (best) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent).clickable(enabled = !applying) {
                applying = true
                scope.launch {
                    library.changeInBackground { it.applyRelease(id, candidate.source, candidate.id) }
                    applied()
                }
            }.padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Picture(candidate.thumbnail, Modifier.size(56.dp)) { candidate.thumbnail?.let { URL(it).openStream().use(BitmapFactory::decodeStream) } }
            Column {
                Text("${candidate.artist} – ${candidate.title}", style = MaterialTheme.typography.titleMedium)
                val source = if (candidate.source == Source.DISCOGS) "Discogs" else "MusicBrainz"
                for (line in listOf(listOf(candidate.year, candidate.label, candidate.catalogueNumber), listOf(candidate.country, candidate.format, source))) {
                    Text(line.filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = secondary)
                }
                if (candidate.reason.isNotEmpty()) {
                    Text((if (best) "★ " else "✓ ") + candidate.reason, style = MaterialTheme.typography.bodySmall, color = if (best) MaterialTheme.colorScheme.primary else secondary)
                }
            }
        }
    }
}

/** A bitmap loaded off the main thread, a blank until then: one that fails to load, a thumbnail offline, stays blank. */
@Composable
fun Picture(key: Any?, modifier: Modifier, load: () -> Bitmap?) {
    val bitmap by produceState<ImageBitmap?>(null, key) {
        value = withContext(Dispatchers.IO) { runCatching { load()?.asImageBitmap() }.getOrNull() }
    }
    Box(modifier.background(MaterialTheme.colorScheme.surfaceVariant)) {
        bitmap?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
    }
}
