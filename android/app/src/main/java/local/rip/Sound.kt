package local.rip

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.rip_ffi.Colour
import uniffi.rip_ffi.Sound
import uniffi.rip_ffi.TrackIndex
import uniffi.rip_ffi.sideName

/** The processing chain's settings, applied as they change: the colour first, the rest folded under Fine-tune. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SoundControls(sound: Sound, set: (Sound) -> Unit) {
    var fine by rememberSaveable { mutableStateOf(false) }
    Text("Colour", style = MaterialTheme.typography.titleMedium)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Colour.entries.forEach { colour ->
            FilterChip(
                sound.colour == colour,
                { set(sound.copy(colour = colour)) },
                { Text(colour.name.lowercase().replaceFirstChar { it.uppercase() }) },
            )
        }
    }
    var intensity by remember(sound.intensity) { mutableFloatStateOf(sound.intensity) }
    Text("Intensity")
    Slider(
        intensity,
        { intensity = it },
        enabled = sound.colour != Colour.NEUTRAL,
        onValueChangeFinished = { set(sound.copy(intensity = intensity)) },
    )
    Row(Modifier.fillMaxWidth().clickable { fine = !fine }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Fine-tune", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        Icon(if (fine) Icons.Filled.ExpandLess else Icons.Filled.ExpandMore, null)
    }
    if (!fine) return
    Toggle("Declick", sound.declick) { set(sound.copy(declick = it)) }
    var clickSensitivity by remember(sound.declickSensitivity) { mutableFloatStateOf(sound.declickSensitivity) }
    Text("Declick sensitivity")
    Slider(
        clickSensitivity,
        { clickSensitivity = it },
        enabled = sound.declick,
        onValueChangeFinished = { set(sound.copy(declickSensitivity = clickSensitivity)) },
    )
    Toggle("Decrackle", sound.decrackle) { set(sound.copy(decrackle = it)) }
    var sensitivity by remember(sound.decrackleSensitivity) { mutableFloatStateOf(sound.decrackleSensitivity) }
    Text("Decrackle sensitivity")
    Slider(
        sensitivity,
        { sensitivity = it },
        enabled = sound.decrackle,
        onValueChangeFinished = { set(sound.copy(decrackleSensitivity = sensitivity)) },
    )
    Toggle("Remove rumble", sound.rumble) { set(sound.copy(rumble = it)) }
    var rumbleHz by remember(sound.rumbleHz) { mutableFloatStateOf(sound.rumbleHz) }
    Text("Rumble below ${rumbleHz.toInt()} Hz")
    Slider(
        rumbleHz,
        { rumbleHz = it },
        enabled = sound.rumble,
        valueRange = 20f..30f,
        steps = 9,
        onValueChangeFinished = { set(sound.copy(rumbleHz = rumbleHz)) },
    )
    Toggle("Mono bass", sound.monoBass) { set(sound.copy(monoBass = it)) }
    var monoBassHz by remember(sound.monoBassHz) { mutableFloatStateOf(sound.monoBassHz) }
    Text("Mono below ${monoBassHz.toInt()} Hz")
    Slider(
        monoBassHz,
        { monoBassHz = it },
        enabled = sound.monoBass,
        valueRange = 80f..150f,
        steps = 6,
        onValueChangeFinished = { set(sound.copy(monoBassHz = monoBassHz)) },
    )
    Toggle("Normalise", sound.normalise) { set(sound.copy(normalise = it)) }
    Toggle("De-ess", sound.deess) { set(sound.copy(deess = it)) }
    var depth by remember(sound.deessIntensity) { mutableFloatStateOf(sound.deessIntensity) }
    Text("De-ess depth")
    Slider(
        depth,
        { depth = it },
        enabled = sound.deess,
        onValueChangeFinished = { set(sound.copy(deessIntensity = depth)) },
    )
}

@Composable
fun Toggle(label: String, checked: Boolean, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f))
        Switch(checked, change)
    }
}

/** A track's own sound, else the album's. */
@Composable
fun TrackSoundDialog(library: Library, id: String, side: Int, track: Int, dismiss: () -> Unit) {
    val album = library.album(id) ?: return
    val own = album.sides.getOrNull(side)?.tracks?.getOrNull(track)?.sound
    fun set(sound: Sound?) = library.change { it.setSound(id, TrackIndex(side.toUInt(), track.toUInt()), sound) }
    AlertDialog(
        onDismissRequest = dismiss,
        confirmButton = { TextButton(dismiss) { Text("Done") } },
        title = { Text("${sideName(side.toUInt())}${track + 1} sound") },
        text = {
            Column {
                Toggle("Own sound", own != null) { set(if (it) album.sound else null) }
                own?.let { SoundControls(it) { sound -> set(sound) } }
            }
        },
    )
}
