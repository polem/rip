package local.rip

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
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
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.launch
import uniffi.rip_ffi.Album
import uniffi.rip_ffi.PhotoKind
import uniffi.rip_ffi.sideName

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
                    val file = photo.file?.let { library.file(album, it) }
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
                            val file = photo.file?.takeIf { kind == PhotoKind.Front } ?: return@DropdownMenuItem
                            scope.launch {
                                library.changeInBackground { it.photoCover(album.id, index.toUInt(), sleeveCover(BitmapFactory.decodeFile(library.file(album, file).path))) }
                            }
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

/**
 * The sleeve's front out of its photo: the centre square at 1200 px, JPEG. Not straightened, which would take OpenCV
 * or a perspective fit of our own.
 */
fun sleeveCover(photo: Bitmap): ByteArray {
    val side = minOf(photo.width, photo.height)
    val square = Bitmap.createBitmap(photo, (photo.width - side) / 2, (photo.height - side) / 2, side, side)
    return Bitmap.createScaledBitmap(square, 1200, 1200, true).jpeg()
}

fun Bitmap.jpeg(): ByteArray = ByteArrayOutputStream().also { compress(Bitmap.CompressFormat.JPEG, 85, it) }.toByteArray()
