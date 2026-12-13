// Open in another app: the item's original file fetched into the app's cache, with no Android
// types but a cache directory, so host tests run it (docs/design/android-screens.md, "Open in
// another app").
package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.core.HttpClient
import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.StreamTimeouts
import java.io.File
import java.io.IOException
import java.time.Duration
import kotlinx.coroutines.Dispatchers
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

/** How a fetch ended. */
sealed interface Fetched {
    data class Ready(val file: File) : Fetched
    data class Failed(val reason: FetchFailure) : Fetched
}

/** A file name safe to keep in a directory of the cache: no separators or control characters, never hidden or empty. */
fun safeFileName(name: String?): String {
    val cleaned = name.orEmpty()
        .map { if (it == '/' || it == '\\' || it.isISOControl() || it == ':') '_' else it }
        .joinToString("")
        .trimStart('.')
        .trim()
    return cleaned.ifEmpty { "file" }.take(MAX_NAME)
}

private const val MAX_NAME = 120

/** Whether writing failed for want of room on the device (`ENOSPC`). */
fun isNoRoom(e: IOException): Boolean =
    e.message?.let { it.contains("ENOSPC") || it.contains("No space left", ignoreCase = true) } == true

/**
 * Fetches items' files into `open/<item id>/<file name>` under [cacheDir] through the core's
 * [client] (the app's one OkHttp client in the app), streamed to a `.part` file that is renamed
 * once complete, so a file of that name is always whole. Android may clear the cache.
 */
class OpenElsewhere(private val client: HttpClient, private val cacheDir: File) {
    /** Where the file [fileName] of the item [itemId] is kept. */
    fun place(itemId: String, fileName: String?): File =
        File(File(File(cacheDir, "open"), safeFileName(itemId)), safeFileName(fileName))

    /** The file already fetched, complete at [size] bytes; null when it must be fetched. */
    fun cached(itemId: String, fileName: String?, size: Long): File? =
        place(itemId, fileName).takeIf { it.isFile && it.length() == size }

    /**
     * Fetches [request] for the item [itemId], reporting the bytes written to [progress]. A
     * cancelled fetch leaves no file behind.
     */
    suspend fun fetch(itemId: String, fileName: String?, request: HttpRequest, progress: (Long) -> Unit): Fetched {
        val target = place(itemId, fileName)
        val part = File(target.parentFile, target.name + ".part")
        var done = false
        try {
            val opened = try {
                client.open(request, TIMEOUTS)
            } catch (e: HttpException) {
                return Fetched.Failed(FetchFailure.NoAnswer)
            }
            val body = opened.body
            try {
                if (opened.head.status.toInt() !in 200..299) return Fetched.Failed(FetchFailure.Refused)
                withContext(Dispatchers.IO) {
                    target.parentFile?.mkdirs()
                    part.outputStream().use { out ->
                        var written = 0L
                        while (true) {
                            val chunk = body.nextChunk() ?: break
                            out.write(chunk)
                            written += chunk.size
                            progress(written)
                        }
                    }
                    if (!part.renameTo(target)) throw IOException("the fetched file could not be renamed")
                }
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
