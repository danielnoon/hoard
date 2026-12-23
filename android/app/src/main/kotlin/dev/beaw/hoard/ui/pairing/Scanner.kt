// What the scanner does with the texts the camera reads, free of Android types so host
// tests run it (docs/design/android.md, "The scanner").
package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.core.pairingLinkAddress
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** What the screen is to do about a text read from the camera. */
sealed interface ScanEvent {
    /** A pairing link: look at it. */
    data class Pairing(val text: String) : ScanEvent

    /** A code that is not Hoard's: show the note for [NOTE_MILLIS]. */
    data object NotHoards : ScanEvent
}

const val NOTE_MILLIS = 3_000L

/** How long the frames must be without the code last acted on before it may act again. */
const val GONE_MILLIS = 1_000L

/** What the scanner's window shows: the picture, a page for a camera that cannot be opened or is refused, or nothing yet. */
enum class CameraPage { None, Picture, Failed, Refused }

/** Which [CameraPage]: the permission decides first, then whether the camera opened. */
fun cameraPage(granted: Boolean, prompting: Boolean, failed: Boolean): CameraPage = when {
    granted -> if (failed) CameraPage.Failed else CameraPage.Picture
    prompting -> CameraPage.None
    else -> CameraPage.Refused
}

/**
 * Reads arrive on the camera's analysis thread, many a second. A pairing link is acted
 * on once, and nothing else is until [resume]; the text last acted on is ignored until the
 * frames have been without it for [GONE_MILLIS], so a code still in view does not act again
 * after a frame too blurred to read. A text that
 * is not a pairing link shows the note for three seconds from when it first showed,
 * however often it is read meanwhile.
 */
class ScanState(private val now: () -> Long) {
    private var lastActed: String? = null

    /** When the first of the latest frames without [lastActed] was read; null after one with it. */
    private var goneSince: Long? = null
    private var noteUntil = 0L

    /** A code is acted on and not resumed: the analyzer skips decoding. */
    @get:Synchronized
    var acting = false
        private set

    @Synchronized
    fun read(text: String): ScanEvent? {
        if (acting) return null
        if (text == lastActed) return null
        if (pairingLinkAddress(text) != null) {
            acting = true
            lastActed = text
            goneSince = null
            noteUntil = 0L
            return ScanEvent.Pairing(text)
        }
        if (notHoardsShowing()) return null
        noteUntil = now() + NOTE_MILLIS
        return ScanEvent.NotHoards
    }

    /** Every text decoded in one frame: a pairing link wins over the others. */
    @Synchronized
    fun readAll(texts: List<String>): ScanEvent? {
        // A frame that holds the code last acted on is ignored whole.
        if (lastActed != null && lastActed in texts) {
            goneSince = null
            return null
        }
        val since = goneSince ?: now().also { goneSince = it }
        if (now() - since >= GONE_MILLIS) lastActed = null
        val text = texts.firstOrNull { pairingLinkAddress(it) != null } ?: texts.firstOrNull() ?: return null
        return read(text)
    }

    @Synchronized
    fun notHoardsShowing(): Boolean = now() < noteUntil

    /** The action for [text] never ran (the screen was left first): it may act again. */
    @Synchronized
    fun forget(text: String) {
        if (lastActed == text) {
            lastActed = null
            acting = false
        }
    }

    /** The code acted on came to nothing, or the scanner is back: scanning goes on. */
    @Synchronized
    fun resume() {
        acting = false
        // No frame was read meanwhile, so the time away does not count.
        goneSince = null
    }
}

/**
 * Runs [action], for the code [text] of [scan], in this scope, called from the analysis
 * thread. When the scope is cancelled before the action starts (a rotation), even before
 * this is called, the code is forgotten, so it does not stay ignored nor the scan stopped.
 */
fun CoroutineScope.actOn(scan: ScanState, text: String, action: () -> Unit) {
    var started = false
    launch {
        started = true
        action()
    }.invokeOnCompletion { if (!started) scan.forget(text) }
}
