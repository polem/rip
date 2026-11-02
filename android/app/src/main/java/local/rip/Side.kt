package local.rip

import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.delay
import uniffi.rip_ffi.Playhead
import uniffi.rip_ffi.Side
import uniffi.rip_ffi.SnapMode
import uniffi.rip_ffi.Track
import uniffi.rip_ffi.sideName

/// A side's cut editor above its tracks, beside them when the screen is wider than tall.
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SideScreen(library: Library, id: String, index: Int, identify: (Int) -> Unit) {
    val album = library.album(id) ?: return
    val side = album.sides.getOrNull(index) ?: return
    var count by remember(side.tracks.size) { mutableIntStateOf(side.tracks.size) }
    var playhead by remember { mutableStateOf<Playhead?>(null) }
    var listening by remember { mutableStateOf("Processed") }
    // Where "Play around" pauses.
    var playUntil by remember { mutableStateOf<ULong?>(null) }
    var soundOf by remember { mutableStateOf<Int?>(null) }
    val playing = playhead?.playing == true
    fun play(from: ULong, until: ULong? = null) {
        playUntil = until
        library.run { library.ripper.play(id, index.toUInt(), from, listening != "Raw", listening == "Clicks") }
        playhead = library.ripper.position()
    }
    fun pause() {
        playUntil = null
        library.run { library.ripper.pause() }
        playhead = library.ripper.position()
    }
    LaunchedEffect(playing) {
        while (playing) {
            delay(50)
            playhead = library.ripper.position()
            val until = playUntil
            if (until != null && (playhead?.frame ?: 0uL) >= until) pause()
        }
    }
    DisposableEffect(id, index) { onDispose { library.run { library.ripper.stopPlayback() } } }
    Page("Side ${sideName(index.toUInt())}") {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val wide = maxWidth > maxHeight
            val editor = @Composable { modifier: Modifier ->
                Column(modifier) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button({ if (playing) pause() else play(playhead?.frame?.takeIf { it < side.frames } ?: 0uL) }) {
                            Text(if (playing) "Pause" else "Play")
                        }
                        listOf("Raw", "Processed", "Clicks").forEach { mode ->
                            FilterChip(listening == mode, {
                                listening = mode
                                playhead?.takeIf { it.playing }?.let { play(it.frame, playUntil) }
                            }, { Text(mode) })
                        }
                    }
                    CutEditor(
                        library, id, index, side, playhead?.frame, playing,
                        moveHead = { frame -> if (playing) play(frame) else playhead = Playhead(frame, false, listening != "Raw") },
                        playAround = { frame -> play(frame - minOf(frame, 3uL * side.rate), frame + 3uL * side.rate) },
                    )
                }
            }
            val tracks = @Composable { modifier: Modifier ->
                LazyColumn(modifier) {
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
                        }
                    }
                    item {
                        OutlinedButton({ library.change { it.autoSplit(id, index.toUInt()) } }) { Text("Auto split") }
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                            TextButton({ count = max(1, count - 1) }) { Text("−") }
                            Text(trackCount(count))
                            TextButton({ count += 1 }) { Text("+") }
                            OutlinedButton({ library.change { it.resplit(id, index.toUInt(), count.toUInt()) } }) { Text("Split") }
                            OutlinedButton({ library.change { it.resplit(id, index.toUInt(), null) } }) { Text("At silences") }
                        }
                        OutlinedButton({ library.change { it.tighten(id, index.toUInt()) } }) { Text("Trim silences") }
                        Text("Auto split cuts after the release's tracklist and keeps its titles; splitting by count or silences loses them; trimming keeps them.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            if (wide) {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    editor(Modifier.weight(1f))
                    tracks(Modifier.weight(1f))
                }
            } else {
                Column {
                    editor(Modifier)
                    Spacer(Modifier.height(8.dp))
                    tracks(Modifier.weight(1f))
                }
            }
        }
    }
    soundOf?.let { TrackSoundDialog(library, id, index, it) { soundOf = null } }
}

private sealed interface Edge {
    /// A track's start or end that touches no other track: the lead-in, the lead-out, around a removed track.
    data class Start(val track: Int) : Edge
    data class End(val track: Int) : Edge
    /// Between track `track` and the next.
    data class Cut(val track: Int) : Edge
}

/// The overview of frames `from until to`.
private class Peaks(val from: Double = 0.0, val to: Double = 0.0, val values: List<Float> = emptyList())

private val snapNames = mapOf(SnapMode.SILENCE to "Silence", SnapMode.BEAT to "Beat", SnapMode.OFF to "No snap")

/// A side's waveform, zoomed and scrolled, with its tracks shaded between their cuts, their beats and bars, and
/// lead-in and lead-out handles: drag one to move it, tap elsewhere to move the playhead, hold a track to join or
/// remove it.
@Composable
private fun CutEditor(
    library: Library,
    id: String,
    index: Int,
    side: Side,
    playhead: ULong?,
    playing: Boolean,
    moveHead: (ULong) -> Unit,
    playAround: (ULong) -> Unit,
) {
    val frames = max(side.frames.toDouble(), 1.0)
    var scale by remember { mutableDoubleStateOf(1.0) }
    // The first frame shown.
    var start by remember { mutableDoubleStateOf(0.0) }
    var width by remember { mutableIntStateOf(0) }
    var peaks by remember { mutableStateOf(Peaks()) }
    var selected by remember { mutableStateOf<Edge?>(null) }
    var dragged by remember { mutableStateOf<Pair<Edge, ULong>?>(null) }
    var menu by remember { mutableStateOf<Int?>(null) }
    val preferences = LocalContext.current.getSharedPreferences("editor", Context.MODE_PRIVATE)
    var snap by remember { mutableStateOf(SnapMode.valueOf(preferences.getString("snapMode", null) ?: SnapMode.SILENCE.name)) }
    var snapMenu by remember { mutableStateOf(false) }
    val analysed = side.tracks.any { it.grid != null }
    val haptic = LocalHapticFeedback.current
    val head by rememberUpdatedState(moveHead)
    val edges = edges(side.tracks).map { if (it.first == dragged?.first) dragged!! else it }
    val name = { track: Int -> "${sideName(index.toUInt())}${track + 1}" }
    val label = { track: Int -> side.tracks[track].title.let { if (it.isEmpty()) name(track) else "${name(track)} $it" } }

    fun scroll(to: Double) {
        start = to.coerceIn(0.0, frames - frames / scale)
    }
    // Down to two seconds across: levels are 50 ms apart.
    fun zoom(to: Double, keeping: Double, at: Double) {
        scale = to.coerceIn(1.0, max(1.0, frames / (2.0 * side.rate.toDouble())))
        scroll(keeping - at * frames / scale)
    }
    fun zoomBy(factor: Double) {
        val visible = { frame: ULong -> frame.toDouble().takeIf { it in start..start + frames / scale } }
        val frame = selected?.let { s -> edges.first { it.first == s }.second }?.let(visible)
            ?: playhead?.let(visible) ?: (start + frames / scale / 2)
        zoom(scale * factor, frame, (frame - start) / (frames / scale))
    }
    fun frameAt(x: Float, width: Int) = (start + x / width * frames / scale).coerceIn(0.0, side.frames.toDouble()).toULong()
    fun edgeNear(x: Float, width: Int, reach: Float) = edges(side.tracks)
        .map { (edge, frame) -> edge to abs(((frame.toDouble() - start) / (frames / scale) * width).toFloat() - x) }
        .filter { it.second < reach }
        .minByOrNull { it.second }?.first
    fun move(edge: Edge, frame: ULong) = library.change {
        when (edge) {
            is Edge.Start -> it.trim(id, index.toUInt(), edge.track.toUInt(), frame, null)
            is Edge.End -> it.trim(id, index.toUInt(), edge.track.toUInt(), null, frame)
            is Edge.Cut -> it.moveCut(id, index.toUInt(), edge.track.toUInt(), frame)
        }
    }
    fun release(edge: Edge, frame: ULong) {
        val snapped = if (snap != SnapMode.OFF) library.run { library.ripper.snap(id, index.toUInt(), frame, snap) } else null
        if (snapped != null) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        move(edge, snapped ?: frame)
        dragged = null
    }

    LaunchedEffect(start, scale, width) {
        delay(30)
        if (width == 0) return@LaunchedEffect
        val (from, to) = start.toULong() to (start + frames / scale).toULong()
        library.background { it.overview(id, index.toUInt(), from, to, (width / 2).toUInt()) }?.let {
            peaks = Peaks(from.toDouble(), to.toDouble(), it)
        }
    }
    LaunchedEffect(playhead) {
        if (playing && dragged == null && playhead != null && playhead.toDouble() !in start..start + frames / scale) {
            scroll(playhead.toDouble() - frames / scale / 10)
        }
    }
    LaunchedEffect(side.tracks.size) { selected = null }

    val accent = MaterialTheme.colorScheme.primary
    val muted = MaterialTheme.colorScheme.outline
    val line = MaterialTheme.colorScheme.onSurface
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = MaterialTheme.colorScheme.onSurface)
    Box {
        Canvas(
            Modifier.fillMaxWidth().height(140.dp).clipToBounds().onSizeChanged { width = it.width }
                .pointerInput(side) {
                    detectTapGestures(
                        onTap = { offset ->
                            selected = edgeNear(offset.x, size.width, 22.dp.toPx())
                            if (selected == null) head(frameAt(offset.x, size.width))
                        },
                        onLongPress = { offset ->
                            val frame = frameAt(offset.x, size.width)
                            menu = side.tracks.indexOfFirst { it.start <= frame && frame < it.end }.takeIf { it >= 0 }
                        },
                    )
                }
                .pointerInput(side, snap) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val edge = edgeNear(down.position.x, size.width, 22.dp.toPx())
                        val from = start
                        var moved = false
                        var pinched = false
                        while (true) {
                            val event = awaitPointerEvent()
                            if (event.changes.none { it.pressed }) break
                            if (event.changes.size > 1) {
                                pinched = true
                                dragged = null
                                val x = event.calculateCentroid().x
                                zoom(scale * event.calculateZoom(), start + x / size.width * frames / scale, (x / size.width).toDouble())
                                event.changes.forEach { it.consume() }
                            } else if (!pinched) {
                                val change = event.changes.first()
                                moved = moved || abs(change.position.x - down.position.x) > viewConfiguration.touchSlop
                                if (moved) {
                                    change.consume()
                                    if (edge != null) {
                                        selected = edge
                                        dragged = edge to frameAt(change.position.x, size.width)
                                    } else {
                                        scroll(from - (change.position.x - down.position.x) / size.width * frames / scale)
                                    }
                                }
                            }
                        }
                        dragged?.let { (edge, frame) -> release(edge, frame) }
                    }
                },
        ) {
            val x = { frame: Double -> ((frame - start) / (frames / scale) * size.width).toFloat() }
            side.tracks.forEachIndexed { i, track ->
                val (left, right) = x(track.start.toDouble()) to x(track.end.toDouble())
                if (right < 0 || left > size.width) return@forEachIndexed
                drawRect(accent.copy(alpha = if (i % 2 == 0) 0.18f else 0.08f), Offset(left, 0f), Size(right - left, size.height))
                clipRect(left, 0f, right, size.height) {
                    drawText(measurer, label(i), Offset(max(left, 0f) + 8f, 4f), labelStyle)
                }
            }
            if (peaks.values.isNotEmpty()) {
                val step = (peaks.to - peaks.from) / peaks.values.size
                peaks.values.forEachIndexed { i, peak ->
                    val frame = peaks.from + i * step
                    val bar = x(frame)
                    if (bar + 1 < 0 || bar > size.width) return@forEachIndexed
                    val height = peak * (size.height - 48f)
                    val heard = side.tracks.any { it.start.toDouble() <= frame && frame < it.end.toDouble() }
                    drawRect(if (heard) accent else muted, Offset(bar, (size.height - height) / 2 + 20f), Size(max(x(frame + step) - bar, 1f), height))
                }
            }
            val span = frames / scale
            side.tracks.forEach { track ->
                val grid = track.grid ?: return@forEach
                val period = side.rate.toDouble() * 60 / grid.bpm
                val pixels = period / span * size.width
                if (4 * pixels < 6.dp.toPx()) return@forEach
                val downbeat = grid.downbeat.toDouble()
                val first = ceil((max(track.start.toDouble(), start) - downbeat) / period).toLong()
                val last = floor((min(track.end.toDouble(), start + span) - downbeat) / period).toLong()
                for (n in first..last) {
                    val bar = n % 4 == 0L
                    if (!bar && pixels < 6.dp.toPx()) continue
                    val thickness = if (bar) 2f else 1f
                    drawRect(line.copy(alpha = if (bar) 0.6f else 0.25f), Offset(x(downbeat + n * period) - thickness / 2, 0f), Size(thickness, size.height))
                }
            }
            edges.forEach { (edge, frame) ->
                val at = x(frame.toDouble())
                val color = if (edge == selected) Color.Red else Color(0xFFFF9800)
                drawRect(color, Offset(at - 2f, 0f), Size(if (edge == selected) 6f else 4f, size.height))
                drawCircle(color, 18f, Offset(at, if (edge is Edge.Cut) size.height - 18f else 18f))
            }
            playhead?.let { drawRect(line, Offset(x(it.toDouble()) - 2f, 0f), Size(4f, size.height)) }
        }
        DropdownMenu(menu != null, { menu = null }) {
            menu?.let { track ->
                Text(label(track), Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.titleSmall)
                if (track + 1 < side.tracks.size) {
                    DropdownMenuItem({ Text("Join with next") }, {
                        menu = null
                        library.change { it.mergeWithNext(id, index.toUInt(), track.toUInt()) }
                    })
                }
                if (side.tracks.size > 1) {
                    DropdownMenuItem({ Text("Remove") }, {
                        menu = null
                        library.change { it.removeTrack(id, index.toUInt(), track.toUInt()) }
                    })
                }
            }
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(cutTime(playhead ?: 0uL, side.rate), Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
        TextButton({ zoomBy(0.5) }, enabled = scale > 1) { Text("−") }
        TextButton({ zoomBy(2.0) }) { Text("+") }
        Box {
            FilterChip(snap != SnapMode.OFF, { snapMenu = true }, { Text(snapNames.getValue(snap)) })
            DropdownMenu(snapMenu, { snapMenu = false }) {
                SnapMode.entries.forEach { mode ->
                    DropdownMenuItem(
                        { Text(if (mode == snap) "✓ ${snapNames.getValue(mode)}" else snapNames.getValue(mode)) },
                        {
                            snap = mode
                            preferences.edit().putString("snapMode", mode.name).apply()
                            snapMenu = false
                        },
                        enabled = mode != SnapMode.BEAT || analysed,
                    )
                }
                if (!analysed) {
                    Text(
                        "Analyse to use the beat grid",
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        TextButton(
            { playhead?.let { frame -> library.change { it.splitAt(id, index.toUInt(), frame) } } },
            enabled = playhead?.let { frame -> side.tracks.any { it.start < frame && frame < it.end } } == true,
        ) { Text("Cut here") }
    }
    val chosen = selected?.let { s -> edges.firstOrNull { it.first == s } }
    if (chosen != null) {
        val (edge, frame) = chosen
        Row(verticalAlignment = Alignment.CenterVertically) {
            val what = when (edge) {
                is Edge.Start -> "${name(edge.track)} start"
                is Edge.End -> "${name(edge.track)} end"
                is Edge.Cut -> "${name(edge.track)} | ${name(edge.track + 1)}"
            }
            Text("$what  ${cutTime(frame, side.rate)}", Modifier.weight(1f))
            TextButton({ playAround(frame) }) { Text("Play around") }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf(-1.0 to "−1 s", -0.1 to "−0.1 s", 0.1 to "+0.1 s", 1.0 to "+1 s").forEach { (seconds, text) ->
                OutlinedButton(
                    { move(edge, max(0.0, frame.toDouble() + seconds * side.rate.toDouble()).toULong()) },
                    Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 4.dp),
                ) { Text(text) }
            }
        }
    } else {
        Text(
            "Drag a cut to move it, tap to move the playhead, hold a track to join or remove it.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/// Each track's start and end, one handle where two tracks touch.
private fun edges(tracks: List<Track>): List<Pair<Edge, ULong>> {
    if (tracks.isEmpty()) return emptyList()
    val edges = mutableListOf<Pair<Edge, ULong>>(Edge.Start(0) to tracks.first().start)
    for (i in 0 until tracks.size - 1) {
        if (tracks[i].end == tracks[i + 1].start) {
            edges += Edge.Cut(i) to tracks[i].end
        } else {
            edges += Edge.End(i) to tracks[i].end
            edges += Edge.Start(i + 1) to tracks[i + 1].start
        }
    }
    edges += Edge.End(tracks.size - 1) to tracks.last().end
    return edges
}

/// `m:ss.t`.
private fun cutTime(frame: ULong, rate: UInt): String {
    val tenths = (frame * 10u / maxOf(rate, 1u).toULong()).toLong()
    return "%d:%02d.%d".format(tenths / 600, tenths / 10 % 60, tenths % 10)
}
