package dev.beaw.hoard.ui.about

import android.content.ClipData
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.SettingsColumn
import dev.beaw.hoard.ui.pairing.PairingTopBar
import kotlinx.coroutines.launch

/**
 * About Hoard: the app, the library shown, the project's pages, Copy details and the
 * licences (docs/design/android-screens.md, "About Hoard").
 */
@Composable
fun AboutScreen(model: AboutViewModel, onBack: () -> Unit, onLicence: () -> Unit, onOpenSource: () -> Unit) {
    val context = LocalContext.current
    val uris = LocalUriHandler.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    val version = remember {
        @Suppress("DEPRECATION") // The overload with flags needs Android 13; minSdk is 31.
        context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
    }
    val library = model.library?.takeIf { it.serverVersion != null }
    val copied = stringResource(R.string.copied)

    val open = { url: String ->
        // No browser to open it in: nothing to do.
        try {
            uris.openUri(url)
        } catch (_: IllegalArgumentException) {
        }
    }

    Scaffold(
        topBar = { PairingTopBar(stringResource(R.string.about_hoard), onBack) },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        SettingsColumn(Modifier.padding(padding)) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                Column(Modifier.fillMaxWidth().padding(vertical = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    LauncherIcon(88.dp)
                    Text(
                        stringResource(R.string.app_name),
                        Modifier.padding(top = 16.dp),
                        style = MaterialTheme.typography.headlineMedium,
                    )
                    Text(
                        stringResource(R.string.version, version),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (library != null) {
                    ListItem(
                        supportingContent = { Text(stringResource(R.string.hoard_server_version, library.serverVersion.orEmpty())) },
                        leadingContent = { Icon(painterResource(R.drawable.dns), null) },
                    ) { Text(library.name) }
                }
                AboutRow(R.drawable.link, stringResource(R.string.website)) { open(WEBSITE_URL) }
                AboutRow(R.drawable.bug_report, stringResource(R.string.report_a_problem)) { open(NEW_ISSUE_URL) }
                AboutRow(R.drawable.content_copy, stringResource(R.string.copy_details)) {
                    val text = copyDetails(
                        version, model.library?.serverVersion,
                        Build.MANUFACTURER, Build.MODEL, Build.VERSION.RELEASE, Build.VERSION.SDK_INT,
                    )
                    scope.launch {
                        clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Hoard details", text)))
                        // Android 13 and later say so themselves.
                        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) snackbar.showSnackbar(copied)
                    }
                }
                AboutRow(R.drawable.description, stringResource(R.string.licence), stringResource(R.string.licence_value), onLicence)
                AboutRow(R.drawable.description, stringResource(R.string.open_source_licences), onClick = onOpenSource)
            }
        }
    }
}

@Composable
private fun AboutRow(icon: Int, title: String, supporting: String? = null, onClick: () -> Unit) {
    ListItem(
        modifier = Modifier.clickable(onClick = onClick),
        supportingContent = supporting?.let { { Text(it) } },
        leadingContent = { Icon(painterResource(icon), null) },
    ) { Text(title) }
}

/** The launcher icon as the system draws it: the adaptive icon with the device's mask. */
@Composable
private fun LauncherIcon(size: Dp) {
    val context = LocalContext.current
    val px = with(LocalDensity.current) { size.roundToPx() }
    val bitmap = remember(px) {
        val icon = context.packageManager.getApplicationIcon(context.packageName)
        Bitmap.createBitmap(px, px, Bitmap.Config.ARGB_8888).also {
            icon.setBounds(0, 0, px, px)
            icon.draw(Canvas(it))
        }.asImageBitmap()
    }
    Image(bitmap, null, Modifier.size(size))
}
