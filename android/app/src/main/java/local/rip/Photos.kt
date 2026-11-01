package local.rip

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.PointF
import android.net.Uri
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import kotlin.math.PI
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.Corner
import uniffi.rip_ffi.PhotoKind
import uniffi.rip_ffi.labelCorners
import uniffi.rip_ffi.sideName
import uniffi.rip_ffi.sleeveCorners

val PhotoKind.name
    get() = when (this) {
        PhotoKind.Front -> "Front"
        PhotoKind.Back -> "Back"
        is PhotoKind.Label -> side?.let { "Label $it" } ?: "Label"
        PhotoKind.Runout -> "Run-out"
        PhotoKind.Other -> "Other"
    }

/** The album's photos, each with what it shows, which the user corrects from its menu. */
@Composable
fun PhotoStrip(library: Library, album: Album) {
    val scope = rememberCoroutineScope()
    val sides = (0 until maxOf(album.sides.size, 2)).map { sideName(it.toUInt()) }
    val kinds = listOf(PhotoKind.Front, PhotoKind.Back, PhotoKind.Label(null)) + sides.map { PhotoKind.Label(it) } + listOf(PhotoKind.Runout, PhotoKind.Other)
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        album.photos.forEachIndexed { index, photo ->
            var open by remember { mutableStateOf(false) }
            var options by remember { mutableStateOf(false) }
            var deleting by remember { mutableStateOf(false) }
            Box {
                Column(Modifier.combinedClickable(onLongClick = { options = true }) { open = true }) {
                    val file = (photo.crop ?: photo.file)?.let { library.file(album, it) }
                    Picture(file, Modifier.size(64.dp)) { file?.let { BitmapFactory.decodeFile(it.path) } }
                    Text(photo.kind.name, style = MaterialTheme.typography.bodySmall)
                }
                DropdownMenu(options, { options = false }) {
                    DropdownMenuItem({ Text("Delete photo", color = MaterialTheme.colorScheme.error) }, {
                        options = false
                        deleting = true
                    })
                }
                if (deleting) {
                    AlertDialog(
                        onDismissRequest = { deleting = false },
                        confirmButton = {
                            TextButton({
                                deleting = false
                                library.change { it.deletePhoto(album.id, index.toUInt()) }
                            }) { Text("Delete") }
                        },
                        dismissButton = { TextButton({ deleting = false }) { Text("Cancel") } },
                        title = { Text("Delete this photo?") },
                        text = { Text("The photo is removed from the album.") },
                    )
                }
                DropdownMenu(open, { open = false }) {
                    kinds.forEach { kind ->
                        DropdownMenuItem({ Text(kind.name) }, {
                            open = false
                            library.change { it.setPhotoKind(album.id, index.toUInt(), kind) }
                            val file = photo.file ?: return@DropdownMenuItem
                            scope.launch { crop(library, album.id, index.toUInt(), kind) { BitmapFactory.decodeFile(library.file(album, file).path) } }
                        })
                    }
                }
            }
        }
    }
}

/** The photo upright, as its EXIF orientation says, at most [size] pixels on its longest side. */
fun upright(context: Context, photo: Uri, size: Int): Bitmap =
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, photo)) { decoder, info, _ ->
        val scale = size.toFloat() / maxOf(info.size.width, info.size.height)
        if (scale < 1) decoder.setTargetSize((info.size.width * scale).toInt(), (info.size.height * scale).toInt())
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }

/** Crops photo [index] of album [id] as what it shows: a sleeve's front to the album's cover, a label to its label. */
suspend fun crop(library: Library, id: String, index: UInt, kind: PhotoKind, photo: () -> Bitmap) {
    when (kind) {
        PhotoKind.Front -> library.changeInBackground { it.photoCover(id, index, sleeveCover(photo())) }
        is PhotoKind.Label -> library.background { labelCrop(photo()) }?.let { label -> library.changeInBackground { it.photoCrop(id, index, label) } }
        PhotoKind.Back, PhotoKind.Runout, PhotoKind.Other -> {}
    }
}

/** The sleeve's front out of its photo, straightened square and upright: 1200 px, JPEG. Without a sleeve found, the centre square. Blocks. */
fun sleeveCover(photo: Bitmap): ByteArray {
    val side = minOf(photo.width, photo.height).toFloat()
    val (x, y) = (photo.width - side) / 2 / photo.width to (photo.height - side) / 2 / photo.height
    val (w, h) = side / photo.width to side / photo.height
    val corners = outline(photo, ::sleeveCorners) ?: listOf(Corner(x, y), Corner(x + w, y), Corner(x + w, y + h), Corner(x, y + h))
    return upright(squared(photo, corners), quarterTurns = true).jpeg()
}

/** The record's label out of its photo, straightened round and upright: 1200 px square, JPEG. Null unless surely found. Blocks. */
fun labelCrop(photo: Bitmap): ByteArray? = outline(photo, ::labelCorners)?.let { upright(squared(photo, it), quarterTurns = false).jpeg() }

/** The corners [find] finds in the photo shrunk to at most 512 pixels on its longest side: enough to find outlines in. */
private fun outline(photo: Bitmap, find: (ByteArray, UInt, UInt) -> List<Corner>?): List<Corner>? {
    val scale = minOf(1f, 512f / maxOf(photo.width, photo.height))
    val small = Bitmap.createScaledBitmap(photo, (photo.width * scale).toInt(), (photo.height * scale).toInt(), true).copy(Bitmap.Config.ARGB_8888, false)
    val rgba = ByteBuffer.allocate(small.byteCount).also(small::copyPixelsToBuffer).array()
    return find(rgba, small.width.toUInt(), small.height.toUInt())
}

/** What of the photo lies within [corners], relative to its size, straightened square: 1200 px, black where out of the photo. */
private fun squared(photo: Bitmap, corners: List<Corner>): Bitmap {
    val side = 1200f
    val from = corners.flatMap { listOf(it.x * photo.width, it.y * photo.height) }.toFloatArray()
    val matrix = Matrix().apply { setPolyToPoly(from, 0, floatArrayOf(0f, 0f, side, 0f, side, side, 0f, side), 0, 4) }
    return Bitmap.createBitmap(side.toInt(), side.toInt(), Bitmap.Config.ARGB_8888).also {
        Canvas(it).apply { drawColor(Color.BLACK) }.drawBitmap(photo, matrix, Paint(Paint.FILTER_BITMAP_FLAG))
    }
}

/**
 * The square turned for its text to read upright, by quarter turns only or by any angle; as it is without text. ML Kit
 * reads text at any angle and tells which way each line runs. Blocks.
 */
private fun upright(square: Bitmap, quarterTurns: Boolean): Bitmap {
    val text = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS).use { Tasks.await(it.process(InputImage.fromBitmap(square, 0))) }
    val lines = text.textBlocks.flatMap { it.lines }.mapNotNull { line ->
        line.cornerPoints?.takeIf { it.size == 4 }?.let { (topLeft, topRight) -> PointF((topRight.x - topLeft.x).toFloat(), (topRight.y - topLeft.y).toFloat()) }
    }
    if (lines.size < 3) return square
    // The longer a line the more it tells; lines across the others, a barcode's digits, tell nothing.
    fun direction(lines: List<PointF>) = atan2(lines.sumOf { it.y.toDouble() }, lines.sumOf { it.x.toDouble() })
    val rough = direction(lines)
    var angle = direction(lines.filter { cos(atan2(it.y.toDouble(), it.x.toDouble()) - rough) > cos(PI / 6) })
    if (quarterTurns) angle = (angle / (PI / 2)).roundToInt() * PI / 2
    return Bitmap.createBitmap(square.width, square.height, Bitmap.Config.ARGB_8888).also {
        Canvas(it).apply {
            drawColor(Color.BLACK)
            rotate(-Math.toDegrees(angle).toFloat(), square.width / 2f, square.height / 2f)
        }.drawBitmap(square, 0f, 0f, Paint(Paint.FILTER_BITMAP_FLAG))
    }
}

fun Bitmap.jpeg(): ByteArray = ByteArrayOutputStream().also { compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray()
