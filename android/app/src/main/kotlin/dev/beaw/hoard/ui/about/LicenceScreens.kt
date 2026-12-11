package dev.beaw.hoard.ui.about

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.mikepenz.aboutlibraries.ui.compose.android.produceLibraries
import com.mikepenz.aboutlibraries.ui.compose.m3.LibrariesContainer
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.SettingsColumn
import dev.beaw.hoard.ui.pairing.PairingTopBar
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The licence texts the app is built with: each under its name, from the assets. */
private val LICENCES = listOf("MIT" to "licences/MIT.txt", "Apache-2.0" to "licences/Apache-2.0.txt")

/** Hoard's licence: both texts, offline, in the monospace style. */
@Composable
fun LicenceScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val texts by produceState(emptyList<Pair<String, String>>()) {
        value = withContext(Dispatchers.IO) {
            LICENCES.map { (name, path) -> name to context.assets.open(path).bufferedReader().use { it.readText() } }
        }
    }
    Scaffold(topBar = { PairingTopBar(stringResource(R.string.licence), onBack) }) { padding ->
        SettingsColumn(Modifier.padding(padding)) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
                for ((name, text) in texts) {
                    Text(name, Modifier.padding(top = 8.dp, bottom = 8.dp), style = MaterialTheme.typography.titleMedium)
                    Text(text, style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace))
                }
            }
        }
    }
}

/**
 * What the app is built with, each with its licence: AboutLibraries' list over the data
 * its plugin makes from the Gradle dependencies and the Rust crates' entries.
 */
@Composable
fun OpenSourceLicencesScreen(onBack: () -> Unit) {
    val libraries by produceLibraries(R.raw.aboutlibraries)
    Scaffold(topBar = { PairingTopBar(stringResource(R.string.open_source_licences), onBack) }) { padding ->
        SettingsColumn(Modifier.padding(padding)) {
            LibrariesContainer(
                libraries,
                Modifier.fillMaxSize(),
                licenseDialogConfirmText = stringResource(R.string.close),
            )
        }
    }
}
