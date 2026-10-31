package local.rip

import android.content.Context
import android.content.Intent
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
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Candidate
import uniffi.rip_ffi.Field
import uniffi.rip_ffi.Line
import uniffi.rip_ffi.Photo
import uniffi.rip_ffi.PhotoKind
import uniffi.rip_ffi.guessPhotoKind
import uniffi.rip_ffi.photoSuggestions
import uniffi.rip_ffi.sideName
import uniffi.rip_ffi.Source

/**
 * An album's release search and photo reads, held by its screen on that screen's [scope] so that they go on, and their
 * results wait, while another tab is shown.
 */
class Identification(private val library: Library, private val context: Context, private val id: String, private val scope: CoroutineScope) {
    var reading by mutableIntStateOf(0)
        private set
    var searching by mutableStateOf(false)
        private set
    var candidates by mutableStateOf<List<Candidate>?>(null)
    var undoable by mutableStateOf(false)
    var pending by mutableStateOf(emptyList<Recognised>())
    var photo: Uri? = null

    fun search() {
        searching = true
        scope.launch {
            candidates = library.background { it.searchAlbum(id) }
            searching = false
        }
    }

    fun read(uri: Uri) {
        reading++
        scope.launch {
            library.background { recognise(context, uri) }?.let { pending = pending + it }
            reading--
        }
    }

    fun confirm(photo: Recognised) {
        pending = pending.drop(1)
        scope.launch {
            keep(library, id, photo)
            if (library.sources.isNotEmpty()) search()
        }
    }
}

/** The photo to confirm and the releases found, over whichever tab is shown. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun IdentificationSheets(library: Library, album: Album, identification: Identification) {
    identification.pending.firstOrNull()?.let { first ->
        ConfirmPhoto(first, identification::confirm) { identification.pending = identification.pending.drop(1) }
    }
    identification.candidates?.let {
        ModalBottomSheet({ identification.candidates = null }) {
            Column(Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState())) {
                Candidates(library, album.id, it) {
                    identification.candidates = null
                    identification.undoable = true
                }
            }
        }
    }
}

/**
 * The album's release, else how to find it; its sleeve photos; its details, each with what its photos show and, as it
 * is typed, what the catalogues know, to tap in.
 */
@Composable
fun AlbumDetails(library: Library, album: Album, identification: Identification) {
    val context = LocalContext.current
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { it.forEach(identification::read) }
    val take = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken -> identification.photo?.takeIf { taken }?.let(identification::read) }
    val reading = identification.reading > 0 || album.id in library.readingSleeve
    val photograph = {
        val file = File(context.cacheDir, "${System.currentTimeMillis()}.jpg")
        identification.photo = FileProvider.getUriForFile(context, "local.rip.photos", file).also(take::launch)
    }
    val choose = { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
    val searchable = library.sources.isNotEmpty()
    val searchLabel = { idle: String -> if (identification.searching) "Searching…" else idle }
    if (album.discogsId != null || album.musicbrainzId != null) {
        ReleaseCard(library, album) {
            Row {
                if (searchable) TextButton(identification::search, enabled = !identification.searching) { Text(searchLabel("Change release")) }
                if (identification.undoable) {
                    TextButton({
                        identification.undoable = false
                        library.change { it.undoRelease(album.id) }
                    }) { Text("Undo release") }
                }
            }
        }
        Spacer(Modifier.height(16.dp))
        Text("Sleeve photos", style = MaterialTheme.typography.titleMedium)
        if (album.photos.isNotEmpty()) PhotoStrip(library, album)
        Row {
            TextButton(photograph) { Text("Take a photo") }
            TextButton(choose, enabled = !reading) { Text("Add from gallery") }
        }
    } else {
        if (album.photos.isNotEmpty()) PhotoStrip(library, album)
        Button(photograph, Modifier.fillMaxWidth()) { Text("Photograph the sleeve") }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(choose, enabled = !reading) { Text("Pick from gallery") }
            if (searchable) OutlinedButton(identification::search, enabled = !identification.searching) { Text(searchLabel("Search releases")) }
        }
    }
    if (reading) {
        Text(if (identification.reading > 0) "Reading…" else "Reading the sleeve…", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Spacer(Modifier.height(16.dp))
    Text("Album", style = MaterialTheme.typography.titleMedium)
    DetailField(library, album, Field.ARTIST, "Artist")
    DetailField(library, album, Field.TITLE, "Album title")
    DetailField(library, album, Field.YEAR, "Year")
    DetailField(library, album, Field.LABEL, "Label")
    DetailField(library, album, Field.CATALOGUE_NUMBER, "Catalogue number")
    DetailField(library, album, Field.BARCODE, "Barcode")
}

/** The release the album was named after, its catalogue pages and Discogs collection status, then [actions]. */
@Composable
private fun ReleaseCard(library: Library, album: Album, actions: @Composable () -> Unit) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Picture(listOf(album.cover, album.discogsId ?: album.musicbrainzId), Modifier.size(64.dp).clip(RoundedCornerShape(8.dp))) {
                    library.cover(album)?.let { BitmapFactory.decodeFile(it.path) }
                }
                Column {
                    Text("${album.artist.ifEmpty { "Unknown artist" }} – ${album.title.ifEmpty { "Untitled" }}", style = MaterialTheme.typography.titleMedium)
                    for (line in listOf(listOf(album.label, album.catalogueNumber, album.country), listOf(album.size, album.year))) {
                        line.filter { it.isNotEmpty() }.takeIf { it.isNotEmpty() }?.let {
                            Text(it.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = secondary)
                        }
                    }
                }
            }
            album.discogsId?.let { ReleaseLink("Discogs", "r$it", "https://www.discogs.com/release/$it") }
            album.musicbrainzId?.let { ReleaseLink("MusicBrainz", it, "https://musicbrainz.org/release/$it") }
            if (album.discogsId != null && library.discogsConnected) CollectionStatus(library, album)
            actions()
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

/** A release's [code], which opens its page in the catalogue. */
@Composable
private fun ReleaseLink(name: String, code: String, url: String) {
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(name)
        TextButton({ context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }) { Text(code) }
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

/**
 * Before side [side] is recorded, a photo of its label, unless the tracklist places tracks on it already: read at once
 * as that side's, for its tracks to be named while recorded. [reading] tells while it is.
 */
@Composable
fun LabelPhoto(library: Library, album: Album, side: String, reading: (Boolean) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var skipped by remember { mutableStateOf(false) }
    var photo by remember { mutableStateOf<Uri?>(null) }
    var pending by remember { mutableStateOf<Recognised?>(null) }
    fun done() {
        busy = false
        reading(false)
    }
    fun read(uri: Uri) {
        busy = true
        reading(true)
        scope.launch {
            pending = library.background { recognise(context, uri, PhotoKind.Label(side)) }
            if (pending == null) done()
        }
    }
    pending?.let { first ->
        ConfirmPhoto(first, { confirmed ->
            pending = null
            scope.launch {
                keep(library, album.id, confirmed)
                done()
            }
        }) {
            pending = null
            done()
        }
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { it?.let(::read) }
    val take = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken -> photo?.takeIf { taken }?.let(::read) }
    val known = album.photos.any { it.kind == PhotoKind.Label(side) } || library.run { library.ripper.nextSideListed(album.id) } != false
    if (skipped || known) return
    Text("Photograph side $side's label", style = MaterialTheme.typography.titleMedium)
    Text("Its titles name the tracks as they are recorded.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton({
            val file = File(context.cacheDir, "${System.currentTimeMillis()}.jpg")
            photo = FileProvider.getUriForFile(context, "local.rip.photos", file).also(take::launch)
        }, enabled = !busy) { Text(if (busy) "Reading…" else "Take a photo") }
        OutlinedButton({ pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, enabled = !busy) { Text("Pick") }
        TextButton({ skipped = true }, enabled = !busy) { Text("Skip") }
    }
}

/** A photo taken or picked, its text read and what it shows guessed, waiting for the user to confirm it. */
class Recognised(val photo: Photo, val jpeg: ByteArray)

/** Keeps a confirmed photo in album [id], read with the others, a sleeve's front as its cover. */
private suspend fun keep(library: Library, id: String, photo: Recognised) {
    library.changeInBackground { it.addPhoto(id, photo.photo, photo.jpeg) }
    if (photo.photo.kind != PhotoKind.Front) return
    val added = library.album(id)?.photos?.size ?: return
    library.changeInBackground { it.photoCover(id, (added - 1).toUInt(), sleeveCover(BitmapFactory.decodeByteArray(photo.jpeg, 0, photo.jpeg.size))) }
}

/** The photo with what it likely shows chosen, for the user to change: a front or back sleeve, or which side's label. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ConfirmPhoto(pending: Recognised, save: (Recognised) -> Unit, cancel: () -> Unit) {
    var kind by remember(pending) { mutableStateOf(pending.photo.kind) }
    val kinds = listOf(PhotoKind.Front, PhotoKind.Back, PhotoKind.Label((kind as? PhotoKind.Label)?.side), PhotoKind.Runout, PhotoKind.Other)
    AlertDialog(
        onDismissRequest = cancel,
        confirmButton = { TextButton({ save(Recognised(pending.photo.copy(kind = kind), pending.jpeg)) }) { Text("Save") } },
        dismissButton = { TextButton(cancel) { Text("Cancel") } },
        title = { Text("What is this photo?") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Picture(pending, Modifier.fillMaxWidth().height(200.dp)) { BitmapFactory.decodeByteArray(pending.jpeg, 0, pending.jpeg.size) }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    kinds.forEach { option ->
                        val label = if (option is PhotoKind.Label) "Label" else option.name
                        FilterChip(option::class == kind::class, { kind = option }, { Text(label) })
                    }
                }
                (kind as? PhotoKind.Label)?.let { label ->
                    Text("Side", style = MaterialTheme.typography.titleSmall)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        (listOf(null) + (0 until 26).map { sideName(it.toUInt()) }).forEach { side ->
                            FilterChip(label.side == side, { kind = PhotoKind.Label(side) }, { Text(side ?: "?") })
                        }
                    }
                }
            }
        },
    )
}

/**
 * The photo's text, line by line with each one's height, its EAN and UPC barcodes and what its text says it shows,
 * [kind] when known; the photo to keep, and the sleeve's front cropped out of it when it is one. Blocks.
 */
private fun recognise(context: Context, photo: Uri, known: PhotoKind? = null): Recognised {
    val image = InputImage.fromFilePath(context, photo)
    val text = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS).use { Tasks.await(it.process(image)) }
    val formats = BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_EAN_13, Barcode.FORMAT_UPC_A, Barcode.FORMAT_UPC_E).build()
    val barcodes = BarcodeScanning.getClient(formats).use { Tasks.await(it.process(image)) }
    // Boxes are upright, as the image is once rotated.
    val height = if (image.rotationDegrees % 180 == 0) image.height else image.width
    val lines = text.textBlocks.flatMap { it.lines }.map { Line(it.text, (it.boundingBox?.height() ?: 0).toFloat() / height) }
    val read = Photo(lines, barcodes.mapNotNull { it.rawValue }, PhotoKind.Other, null)
    val kind = known ?: guessPhotoKind(read, square = false, round = false)
    return Recognised(read.copy(kind = kind), upright(context, photo, 2048).jpeg())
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
