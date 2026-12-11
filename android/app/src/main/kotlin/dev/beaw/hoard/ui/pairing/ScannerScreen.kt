package dev.beaw.hoard.ui.pairing

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.util.Log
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
import androidx.camera.core.TorchState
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
import androidx.compose.runtime.DisposableEffect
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
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.Observer
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.beaw.hoard.R
import dev.beaw.hoard.net.showOpenSettings
import dev.beaw.hoard.ui.theme.HoardTheme
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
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
 * the whole window, always dark. [checking] is a code's look in flight; [onLink] gets a
 * pairing link once and [onCancelCheck] gives the look up, after which scanning goes on. When the camera is refused a page takes the
 * picture's place, whose second button is [onPasteLink].
 */
@Composable
fun ScannerScreen(
    checking: Boolean,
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
        // Android's prompt is up, from this composition's own ask. Whenever the camera
        // is not held and this is false, the refused page shows: a restored `asked`
        // (the camera revoked, the process gone) must not leave the screen blank.
        var prompting by remember { mutableStateOf(!granted && !asked) }
        var openSettings by rememberSaveable { mutableStateOf(false) }
        var note by remember { mutableStateOf(false) }
        var camera by remember { mutableStateOf<Camera?>(null) }
        var torch by remember { mutableStateOf(false) }

        val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
            granted = ok
            prompting = false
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
            if (prompting) {
                asked = true
                launcher.launch(CAMERA)
            }
        }
        // Returning from Android's settings with the camera allowed starts the scanner.
        LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
            if (held(context)) granted = true
        }
        // Dark status and navigation bar icons would vanish over the dark scanner when
        // the system is light; light ones while it shows, as they were after.
        val window = context.activity()?.window
        DisposableEffect(window) {
            val controller = window?.let { WindowCompat.getInsetsController(it, it.decorView) }
            val wasStatus = controller?.isAppearanceLightStatusBars
            val wasNavigation = controller?.isAppearanceLightNavigationBars
            controller?.isAppearanceLightStatusBars = false
            controller?.isAppearanceLightNavigationBars = false
            onDispose {
                if (wasStatus != null) controller.isAppearanceLightStatusBars = wasStatus
                if (wasNavigation != null) controller.isAppearanceLightNavigationBars = wasNavigation
            }
        }
        // The icon follows the camera's own torch state: CameraX turns the torch off when
        // the camera closes (Home, the screen off).
        DisposableEffect(camera) {
            torch = false
            val state = camera?.cameraInfo?.torchState
            val observer = Observer<Int> { torch = it == TorchState.ON }
            state?.observeForever(observer)
            onDispose { state?.removeObserver(observer) }
        }

        val onTexts: (List<String>) -> Unit = { texts ->
            // Called on the analysis thread; the screen acts on the main one.
            scan.readAll(texts)?.let { event ->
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
                CameraPicture(onTexts = onTexts, onCamera = { camera = it })
                Frame(note)
            } else if (!prompting) {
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
                        camera?.cameraControl?.enableTorch(!torch)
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
                BackHandler {
                    onCancelCheck()
                    // Gives the look up: scanning goes on.
                    scan.resume()
                }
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
 * thread, the newest frame only. [onTexts] is called on that thread with every text one frame holds.
 */
@Composable
private fun CameraPicture(onTexts: (List<String>) -> Unit, onCamera: (Camera?) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }
    val currentTexts by rememberUpdatedState(onTexts)
    val currentCamera by rememberUpdatedState(onCamera)

    LaunchedEffect(lifecycleOwner) {
        var provider: ProcessCameraProvider? = null
        var executor: java.util.concurrent.ExecutorService? = null
        var bound = emptyArray<androidx.camera.core.UseCase>()
        try {
            val cameras = ProcessCameraProvider.awaitInstance(context)
            provider = cameras
            // The back camera when there is one, else the first there is (a device may
            // have only a front or an external one).
            val selector = if (cameras.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                CameraSelector.DEFAULT_BACK_CAMERA
            } else {
                CameraSelector.Builder().addCameraFilter { it.take(1) }.build()
            }
            val analysisExecutor = Executors.newSingleThreadExecutor()
            executor = analysisExecutor
            val reader = BarcodeReader(BarcodeReader.Options(formats = setOf(BarcodeReader.Format.QR_CODE)))
            val preview = Preview.Builder().build().apply { setSurfaceProvider { request = it } }
            val analysis = ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
                .apply {
                    setAnalyzer(analysisExecutor) { image ->
                        image.use {
                            currentTexts(reader.read(it).mapNotNull { result -> result.text })
                        }
                    }
                }
            bound = arrayOf(preview, analysis)
            currentCamera(cameras.bindToLifecycle(lifecycleOwner, selector, preview, analysis))
            awaitCancellation()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // A camera that cannot be opened leaves the scanner without a picture; Close
            // still works.
            Log.w("Pairing", "The camera could not be opened", e)
        } finally {
            if (bound.isNotEmpty()) provider?.unbind(*bound)
            executor?.shutdown()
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
