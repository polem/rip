package local.rip

import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.launch

@Composable
fun SettingsScreen(library: Library) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var connecting by remember { mutableStateOf(false) }
    Page("Settings") {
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
    }
}
