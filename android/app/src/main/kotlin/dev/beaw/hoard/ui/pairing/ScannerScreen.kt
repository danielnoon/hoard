package dev.beaw.hoard.ui.pairing

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.hardware.display.DisplayManager
import android.util.Size
import android.util.Log
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.annotation.DrawableRes
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.TorchState
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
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
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.statusBars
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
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
 * pairing link once and [onCancelCheck] gives the look up, after which scanning goes on.
 * [scan] is held by the caller, so a rotation keeps the code last acted on. When the
 * camera is refused, or cannot be opened, a page takes the picture's place; its last
 * button is [onPasteLink].
 */
@Composable
fun ScannerScreen(
    scan: ScanState,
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
        var granted by remember { mutableStateOf(held(context)) }
        var asked by rememberSaveable { mutableStateOf(false) }
        // Android's prompt is up, from this composition's own ask. Whenever the camera
        // is not held and this is false, the refused page shows: a restored `asked`
        // (the camera revoked, the process gone) must not leave the screen blank.
        var prompting by remember { mutableStateOf(!granted && !asked) }
        var openSettings by rememberSaveable { mutableStateOf(false) }
        var note by remember { mutableStateOf(false) }
        var camera by remember { mutableStateOf<Camera?>(null) }
        // The camera could not be opened; Try again counts [attempt] up to bind it again.
        var failed by remember { mutableStateOf(false) }
        var attempt by remember { mutableIntStateOf(0) }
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

        // Scanning goes on once no look is in flight; the code still in view does not act again.
        LaunchedEffect(checking) { if (!checking) scan.resume() }

        val onTexts: (List<String>) -> Unit = { texts ->
            // Called on the analysis thread; the screen acts on the main one.
            scan.readAll(texts)?.let { event ->
                when (event) {
                    is ScanEvent.Pairing -> scope.actOn(scan, event.text) {
                        haptic.performHapticFeedback(HapticFeedbackType.Confirm)
                        onLink(event.text)
                    }
                    ScanEvent.NotHoards -> scope.launch {
                        note = true
                        delay(NOTE_MILLIS)
                        note = false
                    }
                }
            }
        }

        Box(Modifier.fillMaxSize().background(Color.Black)) {
            val page = cameraPage(granted, prompting, failed)
            if (page == CameraPage.Picture) {
                CameraPicture(
                    attempt = attempt,
                    acting = { scan.acting },
                    onTexts = onTexts,
                    onCamera = { camera = it },
                    onFailed = { failed = true },
                )
                Scrims()
                Frame(note)
            } else if (page == CameraPage.Failed) {
                ScannerPage(
                    icon = R.drawable.no_photography,
                    title = stringResource(R.string.camera_failed_title),
                    body = stringResource(R.string.camera_failed_body),
                    button = stringResource(R.string.try_again),
                    onButton = {
                        failed = false
                        attempt++
                    },
                    onPasteLink = onPasteLink,
                )
            } else if (page == CameraPage.Refused) {
                ScannerPage(
                    icon = R.drawable.photo_camera,
                    title = stringResource(R.string.camera_refused_title),
                    body = stringResource(R.string.camera_refused_body),
                    button = stringResource(if (openSettings) R.string.open_settings else R.string.allow_camera),
                    onButton = {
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

/** The top bar's height under the status bar: a 48 dp button and 4 dp above and below. */
private val TopBar = 56.dp

/** What the hint and the note beneath the frame are given: two lines of the hint and the note's one. */
private val HintRoom = 48.dp

/** The note's extra room beneath the hint while it shows. */
private val NoteRoom = 32.dp

/** The gap between the frame and the hint. */
private val HintGap = 16.dp

/** The frame's side while the window is tall enough, and the least it shrinks to. */
private val FrameSide = 250.dp
private val FrameLeast = 96.dp

/**
 * Keeps the top bar's buttons and the hint legible over a bright picture: a black
 * gradient, 60% through the status bar and the bar and clear 32 dp below them.
 */
@Composable
private fun Scrims() {
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + TopBar
    // Full strength through the status bar and the whole top bar, clear 32 dp below it.
    val fade = 32.dp
    val solid = top / (top + fade)
    Box(
        Modifier.fillMaxWidth().height(top + fade).background(
            Brush.verticalGradient(
                0f to Color.Black.copy(alpha = 0.6f),
                solid to Color.Black.copy(alpha = 0.6f),
                1f to Color.Transparent,
            ),
        ),
    )
}

/**
 * The square frame, 250 dp wide while the window is tall enough and smaller (to 96 dp)
 * when the height left after the top bar, the hint and the navigation bar is less, with the hint and, while
 * it shows, the note beneath, inside the window.
 */
@Composable
private fun Frame(note: Boolean) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val bar = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + TopBar
        val navigation = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        // The frame is centred in what is left between the top bar and the hint's room above
        // the navigation bar; the hint sits right under it.
        val room = HintRoom + if (note) NoteRoom else 0.dp
        val bottom = maxHeight - navigation - HintGap - room
        val side = minOf(FrameSide, maxOf(FrameLeast, bottom - bar))
        val centre = maxOf((bar + bottom) / 2, bar + side / 2)
        Box(
            Modifier.align(Alignment.TopCenter).padding(top = centre - side / 2).size(side)
                .border(3.dp, Color.White, RoundedCornerShape(24.dp)),
        )
        Column(
            Modifier.align(Alignment.TopCenter).fillMaxWidth().padding(top = centre + side / 2 + HintGap, start = 24.dp, end = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                Modifier.background(Color.Black.copy(alpha = 0.45f), RoundedCornerShape(16.dp)).padding(horizontal = 16.dp, vertical = 8.dp),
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
}

/** A page that takes the picture's place: icon, title, body, a filled [button] and Paste a link instead. */
@Composable
private fun ScannerPage(
    @DrawableRes icon: Int,
    title: String,
    body: String,
    button: String,
    onButton: () -> Unit,
    onPasteLink: () -> Unit,
) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(painterResource(icon), null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(16.dp))
        Text(title, color = Color.White, style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        Spacer(Modifier.height(8.dp))
        Text(body, color = Color.White, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
        Spacer(Modifier.height(24.dp))
        Button(onClick = onButton) { Text(button) }
        TextButton(onClick = onPasteLink) { Text(stringResource(R.string.paste_a_link_instead)) }
    }
}

/** How long an error the camera had before it was bound may stand before it counts. */
private const val STALE_ERROR_MILLIS = 3_000L

/** Whether [state] says the camera cannot be had. A recoverable error that CameraX retries does not. */
private fun cameraLost(state: CameraState): Boolean {
    val error = state.error ?: return false
    return state.type == CameraState.Type.CLOSED ||
        error.code in setOf(
            CameraState.ERROR_CAMERA_IN_USE,
            CameraState.ERROR_MAX_CAMERAS_IN_USE,
            CameraState.ERROR_CAMERA_DISABLED,
            CameraState.ERROR_CAMERA_FATAL_ERROR,
        )
}

/**
 * The camera, bound to the composition's lifecycle for as long as this is composed:
 * CameraX's picture, and each frame read for QR codes by zxing-cpp on one background
 * thread, the newest frame only. [onTexts] is called on that thread with every text one frame holds.
 */
@Composable
private fun CameraPicture(
    attempt: Int,
    acting: () -> Boolean,
    onTexts: (List<String>) -> Unit,
    onCamera: (Camera?) -> Unit,
    onFailed: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }
    val currentTexts by rememberUpdatedState(onTexts)
    val currentCamera by rememberUpdatedState(onCamera)
    val currentActing by rememberUpdatedState(acting)
    val currentFailed by rememberUpdatedState(onFailed)

    LaunchedEffect(lifecycleOwner, attempt) {
        var provider: ProcessCameraProvider? = null
        var executor: java.util.concurrent.ExecutorService? = null
        var bound = emptyArray<androidx.camera.core.UseCase>()
        var watched: Pair<androidx.lifecycle.LiveData<CameraState>, Observer<CameraState>>? = null
        var displays: DisplayManager? = null
        var turned: DisplayManager.DisplayListener? = null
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
                // About 1280x720 reads a code well and is cheap to decode.
                .setResolutionSelector(
                    ResolutionSelector.Builder()
                        .setResolutionStrategy(
                            ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
                        )
                        .build(),
                )
                .build()
                .apply {
                    setAnalyzer(analysisExecutor) { image ->
                        image.use {
                            // A code is being acted on: nothing is decoded meanwhile.
                            if (!currentActing()) currentTexts(reader.read(it).mapNotNull { result -> result.text })
                        }
                    }
                }
            bound = arrayOf(preview, analysis)
            // A turn of 180 degrees does not recreate the activity: the use cases are told.
            val display = context.display
            val manager = context.getSystemService(DisplayManager::class.java)
            displays = manager
            val listener = object : DisplayManager.DisplayListener {
                override fun onDisplayAdded(displayId: Int) {}
                override fun onDisplayRemoved(displayId: Int) {}
                override fun onDisplayChanged(displayId: Int) {
                    if (displayId != display?.displayId) return
                    val rotation = manager.getDisplay(displayId)?.rotation ?: return
                    preview.targetRotation = rotation
                    analysis.targetRotation = rotation
                }
            }
            turned = listener
            manager.registerDisplayListener(listener, null)
            display?.rotation?.let {
                preview.targetRotation = it
                analysis.targetRotation = it
            }
            val camera = cameras.bindToLifecycle(lifecycleOwner, selector, preview, analysis)
            currentCamera(camera)
            // bindToLifecycle does not throw when another app holds the camera, it is disabled
            // or too many are open: CameraX reports it here.
            val states = camera.cameraInfo.cameraState
            // The state is the camera's, kept across binds, and observing delivers it at once:
            // an error an earlier bind ended with says nothing of this one.
            var watching = false
            val failure = Observer<CameraState> { state ->
                if (watching && cameraLost(state)) {
                    Log.w("Pairing", "The camera reported an error: ${state.error?.code}")
                    currentFailed()
                }
            }
            watched = states to failure
            states.observeForever(failure)
            watching = true
            // Still the same error after a while, with nothing new reported: it is this bind's too.
            delay(STALE_ERROR_MILLIS)
            states.value?.let(failure::onChanged)
            awaitCancellation()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // A camera that cannot be opened shows its page (Try again binds again).
            Log.w("Pairing", "The camera could not be opened", e)
            currentFailed()
        } finally {
            watched?.let { (states, observer) -> states.removeObserver(observer) }
            turned?.let { displays?.unregisterDisplayListener(it) }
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
