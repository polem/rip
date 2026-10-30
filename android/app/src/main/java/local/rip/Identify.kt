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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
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
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Candidate
import uniffi.rip_ffi.Criteria
import uniffi.rip_ffi.Source
import uniffi.rip_ffi.criteria

/** Reads the sleeve's and labels' photos into search criteria, searches the catalogues, and names the album after the release picked. */
@Composable
fun IdentifyScreen(library: Library, id: String, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var texts by remember { mutableStateOf(emptyList<String>()) }
    var barcodes by remember { mutableStateOf(emptyList<String>()) }
    var reading by remember { mutableIntStateOf(0) }
    var search by remember { mutableStateOf(Criteria(null, null, null, null, null, null)) }
    var searching by remember { mutableStateOf(false) }
    var candidates by remember { mutableStateOf<List<Candidate>?>(null) }
    var photo by remember { mutableStateOf<Uri?>(null) }

    fun read(uri: Uri) {
        reading++
        scope.launch {
            library.background { recognise(context, uri) }?.let { (text, found) ->
                texts = texts + text
                barcodes = barcodes + found
                val read = criteria(texts, barcodes)
                search = search.copy(barcode = read.barcode, catalogueNumber = read.catalogueNumber, year = read.year)
            }
            reading--
        }
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { it.forEach(::read) }
    val take = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken -> photo?.takeIf { taken }?.let(::read) }

    Page("Identify") {
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }) { Text("Choose photos") }
                OutlinedButton({
                    val file = File(context.cacheDir, "${System.currentTimeMillis()}.jpg")
                    photo = FileProvider.getUriForFile(context, "local.rip.photos", file).also(take::launch)
                }) { Text("Take a photo") }
            }
            Text(if (reading > 0) "Reading…" else "${texts.size} photos read", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Field("Barcode", search.barcode) { search = search.copy(barcode = it) }
            Field("Catalogue number", search.catalogueNumber) { search = search.copy(catalogueNumber = it) }
            Field("Label", search.label) { search = search.copy(label = it) }
            Field("Year", search.year) { search = search.copy(year = it) }
            Field("Artist", search.artist) { search = search.copy(artist = it) }
            Field("Title", search.title) { search = search.copy(title = it) }
            Button(
                {
                    searching = true
                    scope.launch {
                        candidates = library.background { it.search(search) }
                        searching = false
                    }
                },
                enabled = !searching,
            ) { Text(if (searching) "Searching…" else "Search") }
            candidates?.let { Candidates(library, id, it, done) }
        }
    }
}

@Composable
private fun Field(label: String, value: String?, change: (String?) -> Unit) =
    OutlinedTextField(value.orEmpty(), { change(it.ifEmpty { null }) }, Modifier.fillMaxWidth(), label = { Text(label) }, singleLine = true)

/** The photo's text, its lines joined, and its EAN and UPC barcodes. Blocks. */
private fun recognise(context: Context, photo: Uri): Pair<String, List<String>> {
    val image = InputImage.fromFilePath(context, photo)
    val text = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS).use { Tasks.await(it.process(image)) }
    val formats = BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_EAN_13, Barcode.FORMAT_UPC_A, Barcode.FORMAT_UPC_E).build()
    val barcodes = BarcodeScanning.getClient(formats).use { Tasks.await(it.process(image)) }
    return text.text to barcodes.mapNotNull { it.rawValue }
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

/** Releases found: picking one names the album and its tracks after it. */
@Composable
private fun Candidates(library: Library, id: String, candidates: List<Candidate>, applied: () -> Unit) {
    val scope = rememberCoroutineScope()
    var applying by remember { mutableStateOf(false) }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Text(if (applying) "Applying…" else "Releases", style = MaterialTheme.typography.titleMedium)
    if (candidates.isEmpty()) Text("Nothing found", color = secondary)
    candidates.forEach { candidate ->
        Row(
            Modifier.fillMaxWidth().clickable(enabled = !applying) {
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
                for (line in listOf(listOf(candidate.year, candidate.label, candidate.catalogueNumber), listOf(candidate.format, source))) {
                    Text(line.filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = secondary)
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
