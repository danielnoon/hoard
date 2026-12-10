package dev.beaw.hoard.ui

import android.content.pm.PackageManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberNavBackStack
import androidx.navigation3.runtime.rememberSaveableStateHolderNavEntryDecorator
import androidx.navigation3.ui.NavDisplay
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.ui.pairing.FirstPairingScreen

/**
 * The screens and the back stack. The app opens on the first pairing screen while no
 * library is paired, else on the library (docs/design/android-screens.md, "Opening the
 * app"). Back pops; the last back leaves the app.
 */
@Composable
fun HoardNavigation(core: HoardCore) {
    val start = remember { if (core.state().libraries.isEmpty()) FirstPairing else Library }
    val backStack = rememberNavBackStack(start)
    val context = LocalContext.current
    val hasCamera = remember {
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    }
    NavDisplay(
        backStack = backStack,
        onBack = { backStack.removeLastOrNull() },
        entryDecorators = listOf(rememberSaveableStateHolderNavEntryDecorator()),
        entryProvider = entryProvider {
            entry<FirstPairing> {
                // The scanner and Pair with a link come with the next slices.
                FirstPairingScreen(hasCamera = hasCamera, onScan = {}, onPairWithLink = {})
            }
            entry<Library> { LibraryStandIn(core) }
        },
    )
}

/** A stand-in for the library's frame: the active library's name, centred. */
@Composable
private fun LibraryStandIn(core: HoardCore) {
    val state by remember(core) { core.libraries() }.collectAsState(core.state())
    val name = state.libraries.firstOrNull { it.id == state.active }?.name.orEmpty()
    Surface(Modifier.fillMaxSize()) {
        Box(contentAlignment = Alignment.Center) {
            Text(name, style = MaterialTheme.typography.headlineMedium)
        }
    }
}
