package local.rip

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

@Composable
fun SettingsScreen(library: Library) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var connecting by remember { mutableStateOf(false) }
    val exportsTree = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        uri?.let { library.run { library.chooseExports(it) } }
    }
    Page("Settings", scrolls = true) {
        Text("Recording", style = MaterialTheme.typography.titleMedium)
        Text("Once music was heard, a recording ends by itself after this long below −50 dB. The silence stays out of the last track.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            val seconds = library.stopAfterSilence
            Text(if (seconds == 0) "Never stop on silence" else "Stop after $seconds s of silence", Modifier.weight(1f))
            TextButton({ library.stopOnSilenceAfter(maxOf(0, seconds - 5)) }, enabled = seconds > 0) { Text("−") }
            TextButton({ library.stopOnSilenceAfter(minOf(120, seconds + 5)) }, enabled = seconds < 120) { Text("+") }
        }
        Text("Sample rate: an input without it records at the nearest it has, never resampled.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        listOf(44_100 to "44.1 kHz", 48_000 to "48 kHz", 96_000 to "96 kHz", 0 to "Device's best (≤ 96 kHz)").forEach { (hz, name) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                RadioButton(library.sampleRate == hz, { library.recordAt(hz) })
                Text(name)
            }
        }
        Spacer(Modifier.height(24.dp))
        Text("Storage", style = MaterialTheme.typography.titleMedium)
        Text("Recordings stay in the app's own storage. Exported tracks are copied into this folder, else into Music/Rip.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Exports folder: ${library.exportsName}", Modifier.weight(1f))
            if (library.exports != null) TextButton({ library.run { library.chooseExports(null) } }) { Text("Default") }
            TextButton({ exportsTree.launch(null) }) { Text("Choose") }
        }
        Spacer(Modifier.height(24.dp))
        Text("Search", style = MaterialTheme.typography.titleMedium)
        Text("Searched after reading photos, and for suggestions while typing. Discogs once connected.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Search Discogs", Modifier.weight(1f))
            Switch(library.searchDiscogs, { library.setSearch(discogs = it) }, enabled = library.discogsConnected)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Search MusicBrainz", Modifier.weight(1f))
            Switch(library.searchMusicBrainz, { library.setSearch(musicBrainz = it) })
        }
        Spacer(Modifier.height(24.dp))
        Text("Names", style = MaterialTheme.typography.titleMedium)
        Text("Names read off photos in capitals are written in title case, with their versions in brackets: SILK'S ANTHEM OF LIFE becomes Silk's Anthem of Life. What you type stays as typed.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Clean names", Modifier.weight(1f))
            Switch(library.cleanNames, library::cleanNames)
        }
        Spacer(Modifier.height(24.dp))
        Text("Discogs", style = MaterialTheme.typography.titleMedium)
        Text("Searches Discogs as you: with covers, and more searches a minute.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (library.discogsConnected) {
            OutlinedButton({ library.run { library.setDiscogsToken(null) } }) { Text("Disconnect") }
        } else {
            Button(
                {
                    connecting = true
                    scope.launch {
                        library.startDiscogs()?.let { CustomTabsIntent.Builder().build().launchUrl(context, it) }
                        connecting = false
                    }
                },
                enabled = !connecting,
            ) { Text(if (connecting) "Connecting…" else "Connect") }
        }
        Spacer(Modifier.height(24.dp))
        Text("AcoustID", style = MaterialTheme.typography.titleMedium)
        Text("Submits the fingerprints of identified tracks as you. Your key is at acoustid.org/api-key.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        var key by remember { mutableStateOf(library.acoustidKey.orEmpty()) }
        OutlinedTextField(
            key,
            { key = it },
            Modifier.fillMaxWidth(),
            label = { Text("User API key") },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
        )
        Button({ library.saveAcoustidKey(key.trim().ifEmpty { null }) }, enabled = key.trim() != library.acoustidKey.orEmpty()) { Text("Save") }
    }
}
