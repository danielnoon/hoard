// Open in another app: an item's file or its original fetched into the app's cache, with no Android
// types but a cache directory, so host tests run it (docs/design/android-screens.md, "Open in
// another app").
package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.core.HttpClient
import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.StreamTimeouts
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.time.Duration
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Why a file could not be fetched. */
enum class FetchFailure {
    /** The device's storage is full. */
    NoRoom,

    /** The library did not answer, or the connection was lost. */
    NoAnswer,

    /** The library answered, but not with the file. */
    Refused,
}

/** Which of an item's files: the one Hoard shows, or a converted item's original. */
enum class Which { Shown, Original }

/** What a fetch is to be made with: the request, or why there is none. */
sealed interface ToFetch {
    data class With(val request: HttpRequest) : ToFetch
    data class Not(val reason: FetchFailure) : ToFetch
}

/** How a fetch ended. */
sealed interface Fetched {
    data class Ready(val file: File) : Fetched
    data class Failed(val reason: FetchFailure) : Fetched
}

/**
 * A file name safe to keep in a directory of the cache: no separators or control characters,
 * never hidden or empty, and short enough in UTF-8 that it fits a file system's 255 bytes with
 * the `.part` of its download; a name cut short keeps its extension.
 */
fun safeFileName(name: String?): String {
    val cleaned = name.orEmpty()
        .map { if (it == '/' || it == '\\' || it.isISOControl() || it == ':') '_' else it }
        .joinToString("")
        .trimStart('.')
        .trim()
        .ifEmpty { "file" }
    if (utf8Length(cleaned) <= MAX_NAME_BYTES) return cleaned
    val dot = cleaned.lastIndexOf('.')
    val extension = if (dot > 0 && cleaned.length - dot <= MAX_EXTENSION) cleaned.substring(dot) else ""
    val base = cleaned.substring(0, cleaned.length - extension.length)
    return cutToBytes(base, MAX_NAME_BYTES - utf8Length(extension)) + extension
}

/** The most bytes a name takes in UTF-8: 255, the usual limit, less the 5 of `.part`. */
private const val MAX_NAME_BYTES = 250

/** The longest ending kept as an extension when a name is cut, its dot included. */
private const val MAX_EXTENSION = 16

private fun utf8Length(text: String): Int = text.toByteArray(Charsets.UTF_8).size

/** The longest start of [text] that takes at most [bytes] in UTF-8, never splitting a character. */
private fun cutToBytes(text: String, bytes: Int): String {
    var used = 0
    var end = 0
    while (end < text.length) {
        val point = text.codePointAt(end)
        val size = when {
            point < 0x80 -> 1
            point < 0x800 -> 2
            point < 0x10000 -> 3
            else -> 4
        }
        if (used + size > bytes) break
        used += size
        end += Character.charCount(point)
    }
    return text.substring(0, end)
}

/** Whether writing failed for want of room on the device (`ENOSPC`). */
fun isNoRoom(e: IOException): Boolean =
    e.message?.let { it.contains("ENOSPC") || it.contains("No space left", ignoreCase = true) } == true

/**
 * Fetches items' files into `open/<item id>/<file name>` under [cacheDir], an original into
 * `open/<item id>/original/<file name>`, through the core's [client] (the app's one OkHttp
 * client in the app), streamed to a `.part` file that is renamed
 * once it holds the file's whole size, so a file of that name is always whole. Android may
 * clear the cache. [sink] opens the `.part` file for writing; a test gives one that fails.
 */
class OpenElsewhere(
    private val client: HttpClient,
    private val cacheDir: File,
    private val sink: (File) -> OutputStream = { it.outputStream() },
) {
    /** Where the file [fileName] of the item [itemId] is kept. */
    fun place(itemId: String, fileName: String?, which: Which = Which.Shown): File {
        val item = File(File(cacheDir, "open"), safeFileName(itemId))
        val directory = if (which == Which.Original) File(item, "original") else item
        return File(directory, safeFileName(fileName))
    }

    /** The file already fetched, complete at [size] bytes; null when it must be fetched. */
    fun cached(itemId: String, fileName: String?, size: Long, which: Which = Which.Shown): File? =
        place(itemId, fileName, which).takeIf { it.isFile && it.length() == size }

    /**
     * Fetches [request] for the item [itemId], whose file is [size] bytes, reporting the bytes
     * written to [progress]. A body that ends short of [size] is a lost connection. A cancelled
     * or failed fetch leaves no file behind, and a fetch first clears the `.part` files a
     * killed process left in the file's directory.
     */
    suspend fun fetch(
        itemId: String,
        fileName: String?,
        request: HttpRequest,
        size: Long,
        which: Which = Which.Shown,
        progress: (Long) -> Unit,
    ): Fetched {
        val target = place(itemId, fileName, which)
        val part = File(target.parentFile, target.name + ".part")
        var done = false
        try {
            withContext(Dispatchers.IO) {
                target.parentFile?.listFiles { file -> file.name.endsWith(".part") }?.forEach { it.delete() }
            }
            val opened = try {
                client.open(request, TIMEOUTS)
            } catch (e: HttpException) {
                return Fetched.Failed(FetchFailure.NoAnswer)
            }
            val body = opened.body
            try {
                if (opened.head.status.toInt() !in 200..299) return Fetched.Failed(FetchFailure.Refused)
                withContext(Dispatchers.IO) {
                    // A shown file named `original` stands where the original's directory goes.
                    target.parentFile?.takeIf { it.isFile }?.delete()
                    target.parentFile?.mkdirs()
                    val written = sink(part).use { out ->
                        var written = 0L
                        while (true) {
                            val chunk = body.nextChunk() ?: break
                            out.write(chunk)
                            written += chunk.size
                            progress(written)
                        }
                        written
                    }
                    if (written != size) return@withContext false
                    if (!part.renameTo(target)) throw IOException("the fetched file could not be renamed")
                    true
                }.let { whole -> if (!whole) return Fetched.Failed(FetchFailure.NoAnswer) }
                done = true
                return Fetched.Ready(target)
            } catch (e: HttpException) {
                return Fetched.Failed(FetchFailure.NoAnswer)
            } catch (e: IOException) {
                return Fetched.Failed(if (isNoRoom(e)) FetchFailure.NoRoom else FetchFailure.NoAnswer)
            } finally {
                body.release()
            }
        } finally {
            // Cancelled or failed: nothing partial stays.
            if (!done) part.delete()
        }
    }

    private companion object {
        /** The head within half a minute; a stall of a minute in the body is a lost connection. */
        val TIMEOUTS = StreamTimeouts(Duration.ofSeconds(30), Duration.ofSeconds(60))
    }
}

/** A file being fetched for another app: its name, and its size in bytes. */
data class Fetching(val name: String, val total: Long)

/** How Open in another app ended. */
sealed interface OpenOutcome {
    /** Offer [file] to Android, as [mediaType]. */
    data class Offer(val file: File, val mediaType: String?) : OpenOutcome
    data class Failed(val reason: FetchFailure) : OpenOutcome
}

/**
 * Open in another app for the viewer, in [scope]: one fetch at a time, a file already fetched
 * offered at once, a cancel that ends the fetch and its dialog. [fetching] is the dialog's
 * file while a fetch runs, [fetched] its bytes so far, and [outcomes] what each ended in, once.
 */
class OpenInAnotherApp(private val opener: OpenElsewhere, private val scope: CoroutineScope) {
    private val dialog = MutableStateFlow<Fetching?>(null)
    val fetching: StateFlow<Fetching?> = dialog

    private val bytes = MutableStateFlow(0L)
    val fetched: StateFlow<Long> = bytes

    val outcomes = Channel<OpenOutcome>(Channel.UNLIMITED)

    private var job: Job? = null

    /**
     * Opens the file [fileName] of the item [itemId], shown as [name], of [size] bytes. [request]
     * is asked for only when the file must be fetched, under the dialog; it may wait, and may
     * end in why there is none.
     */
    fun open(
        itemId: String,
        fileName: String?,
        which: Which,
        name: String,
        size: Long,
        mediaType: String?,
        request: suspend () -> ToFetch,
    ) {
        if (job?.isActive == true) return
        opener.cached(itemId, fileName, size, which)?.let {
            outcomes.trySend(OpenOutcome.Offer(it, mediaType))
            return
        }
        bytes.value = 0
        dialog.value = Fetching(name, size)
        lateinit var mine: Job
        mine = scope.launch(start = CoroutineStart.LAZY) {
            var outcome: OpenOutcome? = null
            try {
                val got = when (val wanted = request()) {
                    is ToFetch.With -> opener.fetch(itemId, fileName, wanted.request, size, which) { bytes.value = it }
                    is ToFetch.Not -> Fetched.Failed(wanted.reason)
                }
                outcome = when (got) {
                    is Fetched.Ready -> OpenOutcome.Offer(got.file, mediaType)
                    is Fetched.Failed -> OpenOutcome.Failed(got.reason)
                }
            } finally {
                // Only this fetch's own job and dialog: a cancelled one ends after a newer one began.
                if (job === mine) {
                    job = null
                    dialog.value = null
                }
                // Sent once this fetch is over, so that a press made on seeing it is taken.
                outcome?.let { outcomes.trySend(it) }
            }
        }
        job = mine
        mine.start()
    }

    /** Cancel: the fetch stops, its dialog closes at once, and nothing of it stays. */
    fun cancel() {
        job?.cancel()
        job = null
        dialog.value = null
    }
}
