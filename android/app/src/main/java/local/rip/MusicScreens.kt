package local.rip

import android.graphics.BitmapFactory
import android.text.format.DateUtils
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Repeat
import androidx.compose.material.icons.filled.RepeatOne
import androidx.compose.material.icons.filled.Shuffle
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import kotlinx.coroutines.delay

@Composable
fun LibraryScreen(music: Music, playback: Playback, open: (MusicAlbum) -> Unit) = Page("Library") {
    var query by remember { mutableStateOf("") }
    OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), placeholder = { Text("Artists, albums, songs") }, singleLine = true)
    val albums = music.albums.filter { album ->
        listOf(album.title, album.artist).plus(album.songs.map { it.title }).any { it.contains(query.trim(), ignoreCase = true) }
    }
    LazyVerticalGrid(GridCells.Adaptive(150.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        items(albums) { album ->
            var menu by remember { mutableStateOf(false) }
            Column(Modifier.combinedClickable(onLongClick = { menu = true }) { open(album) }.padding(vertical = 8.dp)) {
                QueueMenu(menu, { menu = false }) { playback.enqueue(album, album.songs, it) }
                Cover(album.cover, Modifier.fillMaxWidth().aspectRatio(1f))
                Text(album.title.ifEmpty { "Untitled" }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(album.artist, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
fun AlbumPage(album: MusicAlbum, playback: Playback) = Page(album.title.ifEmpty { "Untitled" }) {
    LazyColumn {
        item {
            Cover(album.cover, Modifier.size(240.dp))
            Text(album.artist, style = MaterialTheme.typography.titleMedium)
            album.year?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ playback.play(album, 0) }) { Text("Play") }
                OutlinedButton({ playback.play(album, 0, shuffled = true) }) { Text("Shuffle") }
            }
        }
        itemsIndexed(album.songs) { i, song ->
            var menu by remember { mutableStateOf(false) }
            Row(Modifier.fillMaxWidth().combinedClickable(onLongClick = { menu = true }) { playback.play(album, i) }.padding(vertical = 12.dp)) {
                QueueMenu(menu, { menu = false }) { playback.enqueue(album, listOf(song), it) }
                Text(song.number?.toString() ?: song.file.substringBefore(" - "), Modifier.width(36.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(song.title, Modifier.weight(1f))
                Text(time(song.duration), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            HorizontalDivider()
        }
    }
}

@Composable
fun NowPlayingScreen(playback: Playback) = Page("Now Playing") {
    val song = playback.current ?: return@Page
    var position by remember { mutableLongStateOf(playback.position) }
    LaunchedEffect(Unit) {
        while (true) {
            position = playback.position
            delay(500)
        }
    }
    var seeking by remember { mutableStateOf<Float?>(null) }
    val length = song.durationMs ?: 0
    LazyColumn {
        item {
            Cover(song.artworkData, Modifier.fillMaxWidth().aspectRatio(1f))
            Text(song.title.toString(), style = MaterialTheme.typography.titleLarge)
            Text("${song.artist} · ${song.albumTitle}", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Slider(
                seeking ?: position.coerceAtMost(length).toFloat(),
                { seeking = it },
                onValueChangeFinished = {
                    playback.seek(seeking!!.toLong())
                    position = seeking!!.toLong()
                    seeking = null
                },
                valueRange = 0f..maxOf(length, 1).toFloat(),
            )
            val at = seeking?.toLong() ?: position
            Row {
                Text(time(at), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                Text("−${time(maxOf(length - at, 0))}", style = MaterialTheme.typography.bodySmall)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
                Control(Icons.Filled.Shuffle, playback.shuffle, playback::toggleShuffle)
                Control(Icons.Filled.SkipPrevious) { playback.previous() }
                Control(if (playback.playing) Icons.Filled.Pause else Icons.Filled.PlayArrow, onClick = playback::toggle)
                Control(Icons.Filled.SkipNext) { playback.next() }
                Control(if (playback.repeat == Player.REPEAT_MODE_ONE) Icons.Filled.RepeatOne else Icons.Filled.Repeat, playback.repeat != Player.REPEAT_MODE_OFF, playback::cycleRepeat)
            }
            Spacer(Modifier.height(16.dp))
            Text("Queue", style = MaterialTheme.typography.titleMedium)
        }
        itemsIndexed(playback.queue) { i, item ->
            Row(Modifier.fillMaxWidth().clickable { playback.skipTo(i) }, verticalAlignment = Alignment.CenterVertically) {
                Text(
                    item.title.toString(),
                    Modifier.weight(1f),
                    color = if (i == playback.index) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                )
                if (i > 0) IconButton({ playback.move(i, i - 1) }) { Icon(Icons.Filled.KeyboardArrowUp, "Move up") }
                IconButton({ playback.remove(i) }) { Icon(Icons.Filled.Close, "Remove") }
            }
        }
    }
}

/** Play next and Add to queue, held open by a long press. */
@Composable
private fun QueueMenu(open: Boolean, close: () -> Unit, enqueue: (next: Boolean) -> Unit) {
    DropdownMenu(open, close) {
        DropdownMenuItem({ Text("Play next") }, {
            close()
            enqueue(true)
        })
        DropdownMenuItem({ Text("Add to queue") }, {
            close()
            enqueue(false)
        })
    }
}

/** The song playing, above the tabs: tapping it opens Now Playing. */
@Composable
fun MiniPlayer(playback: Playback, open: () -> Unit) {
    val song = playback.current ?: return
    Surface(tonalElevation = 3.dp) {
        Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Cover(song.artworkData, Modifier.size(48.dp))
            Text(song.title.toString(), Modifier.weight(1f).padding(horizontal = 12.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Control(if (playback.playing) Icons.Filled.Pause else Icons.Filled.PlayArrow, onClick = playback::toggle)
            Control(Icons.Filled.SkipNext) { playback.next() }
        }
    }
}

@Composable
private fun Control(icon: ImageVector, on: Boolean = false, onClick: () -> Unit) {
    IconButton(onClick) { Icon(icon, null, tint = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface) }
}

@Composable
private fun Cover(cover: ByteArray?, modifier: Modifier) = Picture(cover, modifier) { cover?.let { BitmapFactory.decodeByteArray(it, 0, it.size) } }

private fun time(ms: Long) = DateUtils.formatElapsedTime(ms / 1000)
