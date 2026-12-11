// What the scanner does with the texts the camera reads, free of Android types so host
// tests run it (docs/design/android.md, "The scanner").
package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.core.pairingLinkAddress

/** What the screen is to do about a text read from the camera. */
sealed interface ScanEvent {
    /** A pairing link: look at it. */
    data class Pairing(val text: String) : ScanEvent

    /** A code that is not Hoard's: show the note for [NOTE_MILLIS]. */
    data object NotHoards : ScanEvent
}

const val NOTE_MILLIS = 3_000L

/**
 * Reads arrive on the camera's analysis thread, many a second. A pairing link is acted
 * on once, and nothing else is until [resume]; a text that is not one shows the note for
 * three seconds from when it first showed, however often it is read meanwhile.
 */
class ScanState(private val now: () -> Long) {
    private var acting = false
    private var noteUntil = 0L

    @Synchronized
    fun read(text: String): ScanEvent? {
        if (acting) return null
        if (pairingLinkAddress(text) != null) {
            acting = true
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
        val text = texts.firstOrNull { pairingLinkAddress(it) != null } ?: texts.firstOrNull() ?: return null
        return read(text)
    }

    @Synchronized
    fun notHoardsShowing(): Boolean = now() < noteUntil

    /** The code acted on came to nothing: scanning goes on. */
    @Synchronized
    fun resume() {
        acting = false
    }
}
