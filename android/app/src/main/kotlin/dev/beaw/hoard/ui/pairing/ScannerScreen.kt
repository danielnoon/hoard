package dev.beaw.hoard.ui.pairing

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.viewfinder.core.ImplementationMode
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.beaw.hoard.R
import dev.beaw.hoard.net.showOpenSettings
import dev.beaw.hoard.ui.theme.HoardTheme
import java.util.concurrent.Executors
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import zxingcpp.BarcodeReader

private const val CAMERA = Manifest.permission.CAMERA

private fun held(context: Context) =
    context.checkSelfPermission(CAMERA) == PackageManager.PERMISSION_GRANTED

private tailrec fun Context.activity(): Activity? =
    this as? Activity ?: (this as? ContextWrapper)?.baseContext?.activity()

/**
 * The scanner ([docs/design/android-screens.md], "Scanning"): the camera's picture over
 * the whole window, always dark. [checking] is a code's look in flight, with [idle] true
 * when there is neither that nor an outcome waiting; [onLink] gets a pairing link once
 * and [onCancelCheck] gives the look up. When the camera is refused a page takes the
 * picture's place, whose second button is [onPasteLink].
 */
@Composable
fun ScannerScreen(
    checking: Boolean,
    idle: Boolean,
    onLink: (String) -> Unit,
    onCancelCheck: () -> Unit,
    onPasteLink: () -> Unit,
    onClose: () -> Unit,
) {
    HoardTheme(dark = true) {
        val context = LocalContext.current
        val scope = rememberCoroutineScope()
        val haptic = LocalHapticFeedback.current
        val scan = remember { ScanState(SystemClock::elapsedRealtime) }
        var granted by remember { mutableStateOf(held(context)) }
        var asked by rememberSaveable { mutableStateOf(false) }
        var refused by rememberSaveable { mutableStateOf(false) }
        var openSettings by rememberSaveable { mutableStateOf(false) }
        var note by remember { mutableStateOf(false) }
        var camera by remember { mutableStateOf<Camera?>(null) }
        var torch by remember { mutableStateOf(false) }

        val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
            granted = ok
            refused = !ok
            // Android shows no prompt once the camera has been refused twice, and the
            // rationale is false before any refusal too, so it counts only after it was
            // true once (the same rule as for the local network).
            val rationale = context.activity()?.shouldShowRequestPermissionRationale(CAMERA) ?: false
            val prefs = context.getSharedPreferences("local-network", Context.MODE_PRIVATE)
            val seen = prefs.getBoolean("camera-rationale-seen", false)
            if (rationale && !seen) prefs.edit().putBoolean("camera-rationale-seen", true).apply()
            openSettings = showOpenSettings(!ok, rationale, seen)
        }
        LaunchedEffect(Unit) {
            if (!granted && !asked) {
                asked = true
                launcher.launch(CAMERA)
            }
        }
        // Returning from Android's settings with the camera allowed starts the scanner.
        LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
            if (held(context)) {
                granted = true
                refused = false
            }
        }
        // A look that came to nothing (back during it): scanning goes on.
        LaunchedEffect(idle) { if (idle) scan.resume() }

        val onText: (String) -> Unit = { text ->
            // Called on the analysis thread; the screen acts on the main one.
            scan.read(text)?.let { event ->
                scope.launch {
                    when (event) {
                        is ScanEvent.Pairing -> {
                            haptic.performHapticFeedback(HapticFeedbackType.Confirm)
                            onLink(event.text)
                        }
                        ScanEvent.NotHoards -> {
                            note = true
                            delay(NOTE_MILLIS)
                            note = false
                        }
                    }
                }
            }
        }

        Box(Modifier.fillMaxSize().background(Color.Black)) {
            if (granted) {
                CameraPicture(onText = onText, onCamera = { camera = it; torch = false })
                Frame(note)
            } else if (refused) {
                RefusedPage(
                    openSettings = openSettings,
                    onAllow = {
                        if (openSettings) {
                            context.startActivity(
                                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                            )
                        } else {
                            launcher.launch(CAMERA)
                        }
                    },
                    onPasteLink = onPasteLink,
                )
            }
            Row(
                Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 4.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onClose) {
                    Icon(painterResource(R.drawable.close), stringResource(R.string.close), tint = Color.White)
                }
                Spacer(Modifier.weight(1f))
                if (granted && camera?.cameraInfo?.hasFlashUnit() == true) {
                    IconButton(onClick = {
                        torch = !torch
                        camera?.cameraControl?.enableTorch(torch)
                    }) {
                        Icon(
                            painterResource(if (torch) R.drawable.flashlight_on else R.drawable.flashlight_off),
                            stringResource(R.string.torch),
                            tint = Color.White,
                        )
                    }
                }
            }
            if (checking) {
                BackHandler(onBack = onCancelCheck)
                Column(
                    Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.6f)).clickable(enabled = true, onClick = {}),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    CircularProgressIndicator(Modifier.size(48.dp), color = Color.White)
                    Text(
                        stringResource(R.string.checking_the_code),
                        Modifier.padding(top = 16.dp),
                        color = Color.White,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }
            }
        }
    }
}

/** The square frame 250 dp wide, with the hint and, while it shows, the note beneath. */
@Composable
private fun Frame(note: Boolean) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        Box(
            Modifier.align(Alignment.Center).size(250.dp)
                .border(3.dp, Color.White, RoundedCornerShape(24.dp)),
        )
        Column(
            Modifier.align(Alignment.TopCenter).fillMaxWidth().padding(top = maxHeight / 2 + 125.dp + 16.dp, start = 24.dp, end = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                stringResource(R.string.scanner_hint),
                color = Color.White,
                style = MaterialTheme.typography.bodyLarge,
                textAlign = TextAlign.Center,
            )
            if (note) {
                Text(
                    stringResource(R.string.code_not_hoards_body),
                    Modifier.padding(top = 8.dp),
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyLarge,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

/** The page that takes the picture's place when the camera is refused. */
@Composable
private fun RefusedPage(openSettings: Boolean, onAllow: () -> Unit, onPasteLink: () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(painterResource(R.drawable.photo_camera), null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(16.dp))
        Text(
            stringResource(R.string.camera_refused_title),
            color = Color.White,
            style = MaterialTheme.typography.headlineSmall,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            stringResource(R.string.camera_refused_body),
            color = Color.White,
            style = MaterialTheme.typography.bodyLarge,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(24.dp))
        Button(onClick = onAllow) {
            Text(stringResource(if (openSettings) R.string.open_settings else R.string.allow_camera))
        }
        TextButton(onClick = onPasteLink) { Text(stringResource(R.string.paste_a_link_instead)) }
    }
}

/**
 * The camera, bound to the composition's lifecycle for as long as this is composed:
 * CameraX's picture, and each frame read for QR codes by zxing-cpp on one background
 * thread, the newest frame only. [onText] is called on that thread.
 */
@Composable
private fun CameraPicture(onText: (String) -> Unit, onCamera: (Camera?) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }
    val currentText by rememberUpdatedState(onText)
    val currentCamera by rememberUpdatedState(onCamera)

    LaunchedEffect(lifecycleOwner) {
        val provider = ProcessCameraProvider.awaitInstance(context)
        val executor = Executors.newSingleThreadExecutor()
        val reader = BarcodeReader(BarcodeReader.Options(formats = setOf(BarcodeReader.Format.QR_CODE)))
        val preview = Preview.Builder().build().apply { setSurfaceProvider { request = it } }
        val analysis = ImageAnalysis.Builder()
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
            .apply {
                setAnalyzer(executor) { image ->
                    image.use {
                        reader.read(it).firstNotNullOfOrNull { result -> result.text }?.let(currentText)
                    }
                }
            }
        try {
            currentCamera(provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis))
            awaitCancellation()
        } finally {
            provider.unbind(preview, analysis)
            executor.shutdown()
            currentCamera(null)
        }
    }

    request?.let {
        CameraXViewfinder(
            surfaceRequest = it,
            modifier = Modifier.fillMaxSize(),
            // A texture view, so the black behind the scanner's content does not cover
            // the picture, as it would a surface view beneath the window.
            implementationMode = ImplementationMode.EMBEDDED,
            isTapToFocusEnabled = true,
            isPinchToZoomEnabled = true,
        )
    }
}
