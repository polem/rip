package local.rip

import android.graphics.BitmapFactory
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.net.URL
import kotlinx.coroutines.launch
import uniffi.rip_ffi.Album

/** The releases of the user's Discogs collection not ripped yet: tapping one makes a record named after it. */
@Composable
fun CollectionScreen(library: Library, open: (String) -> Unit) = Page("Not ripped") {
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf("") }
    var ripping by remember { mutableStateOf<String?>(null) }
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(query, { query = it }, Modifier.weight(1f), label = { Text("Search") }, singleLine = true)
        OutlinedButton({ scope.launch { library.refreshCollection() } }, enabled = !library.refreshingCollection) { Text("Refresh") }
    }
    if (library.refreshingCollection || ripping != null) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
    val unripped = remember(library.collection, library.albums) { library.unripped }
    val releases = unripped.filter { query.isBlank() || it.artist.contains(query, true) || it.title.contains(query, true) }
    LazyColumn {
        items(releases, key = { it.id }) { release ->
            Row(
                Modifier.fillMaxWidth().clickable(enabled = ripping == null) {
                    ripping = release.id
                    scope.launch {
                        library.ripFromCollection(release)?.let { open(it.id) }
                        ripping = null
                    }
                }.padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Picture(release.thumbnail, Modifier.size(48.dp)) { release.thumbnail?.let { URL(it).openStream().use(BitmapFactory::decodeStream) } }
                Column {
                    Text("${release.artist} – ${release.title}", style = MaterialTheme.typography.titleMedium, maxLines = 1)
                    Text(
                        listOf(release.year, "${release.label} ${release.catalogueNumber}".trim()).filter { it.isNotEmpty() }.joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = secondary,
                        maxLines = 1,
                    )
                }
            }
            HorizontalDivider()
        }
    }
}

/** Whether the album's Discogs release is in the user's collection, with a button to add it when not. */
@Composable
fun CollectionStatus(library: Library, album: Album) {
    val scope = rememberCoroutineScope()
    var adding by remember { mutableStateOf(false) }
    if (library.refreshingCollection && !library.inCollection(album)) {
        Text("Checking your Discogs collection…", color = MaterialTheme.colorScheme.onSurfaceVariant)
    } else if (library.inCollection(album)) {
        Text("✓ In your Discogs collection", color = MaterialTheme.colorScheme.onSurfaceVariant)
    } else {
        OutlinedButton({
            adding = true
            scope.launch {
                library.addToCollection(album)
                adding = false
            }
        }, enabled = !adding) { Text(if (adding) "Adding…" else "Add to Discogs collection") }
    }
}
