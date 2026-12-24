// The viewer's state and commands over the core's ItemViewer, with no Android types so host
// tests run it (docs/design/android.md, "The app's structure"; docs/design/android-screens.md,
// "The viewer" and "The viewer's states").
package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.ui.filePath
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.ItemViewer
import dev.beaw.hoard.core.ViewerAttachment
import dev.beaw.hoard.core.ViewerFile
import dev.beaw.hoard.core.ViewerItem
import dev.beaw.hoard.core.ViewerState
import dev.beaw.hoard.core.ViewerStatus
import dev.beaw.hoard.flows.states
import dev.beaw.hoard.ui.grid.GridLogic
import dev.beaw.hoard.ui.grid.GridReason
import dev.beaw.hoard.ui.grid.reasonOf
import kotlin.math.abs
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.transformWhile

/** How long the thumbnail may stand for the file before a progress ring says it is coming, in milliseconds. */
const val RING_AFTER_MS = 1000L

/** Whether a wait of [waitedMs] for the file shows the ring over the thumbnail: more than a second. */
fun ringShown(waitedMs: Long): Boolean = waitedMs > RING_AFTER_MS

/** What Coil reported when it could not show a picture's file. */
enum class ImageFailure {
    /** The file came, and Android has no decoder for it. */
    Decode,

    /** The file did not come whole: it can be tried again. */
    Fetch,
}

/** What Coil's failure for a picture was, read from the platform's exception. */
enum class ImageError {
    /** The device has no decoder that reads the file's format, or the data is not that format. */
    CannotRead,

    /** The file ended before the picture did. */
    SourceIncomplete,

    /** The file did not come. */
    Network,

    /** Anything else. */
    Unknown,
}

/** Only a decoder that cannot read the file is "can't show"; anything else can be tried again. */
fun imageFailure(error: ImageError): ImageFailure = when (error) {
    ImageError.CannotRead -> ImageFailure.Decode
    ImageError.SourceIncomplete, ImageError.Network, ImageError.Unknown -> ImageFailure.Fetch
}

/** What the viewer draws for the current item, where the media would be. */
sealed interface ViewerPage {
    /** The thumbnail enlarged, until the file is known; a ring over it after a second. */
    data object Waiting : ViewerPage

    /** A picture, drawn from [file]; [animated] for an animated image, which loops. */
    data class Picture(val file: ViewerFile, val animated: Boolean) : ViewerPage

    /** A video, played from [file]. */
    data class Video(val file: ViewerFile) : ViewerPage

    /** A sound, played from [file], with its [cover] attachment or the kind's square. */
    data class Sound(val file: ViewerFile, val cover: ViewerAttachment?) : ViewerPage

    /** A video whose picture this device cannot decode, played as a sound. */
    data class SoundOfVideo(val file: ViewerFile) : ViewerPage

    /**
     * A [video] or a sound this device cannot decode; [format] is its format's name when known.
     * [decodingFailed]: it has a decoder, which failed on this file.
     */
    data class CannotPlay(val video: Boolean, val format: String?, val decodingFailed: Boolean = false) : ViewerPage

    /** A picture Android cannot decode; [typeName] is its format's name when known. */
    data class CannotDecode(val typeName: String?) : ViewerPage

    /** The item or its file could not be read. */
    data class Failed(val reason: GridReason, val canRetry: Boolean) : ViewerPage

    /** The item was deleted while it was open; [hasNext] says whether there is an item after it. */
    data class Gone(val hasNext: Boolean) : ViewerPage
}

/**
 * The shape (width over height) of the picture the player reports: its [width] and [height]
 * (Media3 has applied the rotation) and [pixelRatio]; null while either side is 0.
 */
fun videoAspect(width: Int, height: Int, pixelRatio: Float): Float? {
    if (width <= 0 || height <= 0) return null
    val ratio = if (pixelRatio > 0f) pixelRatio else 1f
    return width * ratio / height
}

/**
 * Whether the viewer closing on [page] shrinks into the item's tile: media does, unless a
 * picture is [zoomed]; a state page fades in place, as the viewer does when the tile or the
 * shape is not known.
 */
fun shrinksIntoTile(page: ViewerPage?, zoomed: Boolean): Boolean = !zoomed && when (page) {
    is ViewerPage.Failed, is ViewerPage.CannotPlay, is ViewerPage.CannotDecode, is ViewerPage.Gone -> false
    else -> true
}

/**
 * Whether a frame laid out [width] by [height] pixels has the [aspect]'s shape, give or take the
 * pixel each side is rounded to: a very wide or tall frame is a few pixels on one side, where a
 * pixel is more than a percent.
 */
fun hasShape(width: Int, height: Int, aspect: Float): Boolean {
    if (width <= 0 || height <= 0 || aspect <= 0f) return false
    return abs(width - height * aspect) <= 1f + aspect || abs(height - width / aspect) <= 1f + 1f / aspect
}

/** Whether the viewer's menu has Open original in another app for [item]. */
fun offersOriginal(item: ViewerItem?): Boolean = item?.original != null

/**
 * What [state] says of fetching the file [which] of the item [itemId] whose path was [path]:
 * its request once it carries the token, or that the library no longer has that file. Null
 * while there is nothing to say yet: no token, the item not read, or another item shown.
 */
fun toFetch(state: ViewerState, itemId: String, which: Which, path: String): ToFetch? {
    val item = state.item?.takeIf { it.id == itemId } ?: return null
    val gone = ToFetch.Not(FetchFailure.Refused)
    if (state.status is ViewerStatus.Gone || state.status is ViewerStatus.Trashed) return gone
    val request = if (which == Which.Shown) item.file?.request else item.original?.request
    return when {
        // Whether it is in the Trash is known once it is read.
        request == null -> gone.takeIf { item.trashed != null }
        filePath(request.url) != path -> gone
        request.asked().authorized -> ToFetch.With(request)
        else -> null
    }
}

/** The title bar's title: the item's title, else its file's name, else nothing. */
fun viewerTitle(item: ViewerItem?): String = item?.title ?: item?.file?.fileName.orEmpty()

/**
 * The title bar's second line, "12 of 1,204": [number] formats a number in the locale and
 * [line] puts the two together. Null for one item, and while the count is not known.
 */
fun positionLine(state: ViewerState, number: (Long) -> String, line: (String, String) -> String): String? {
    val position = state.position ?: return null
    val count = state.count ?: return null
    if (count <= 1uL) return null
    return line(number(position.toLong() + 1), number(count.toLong()))
}

/**
 * What the player reported, [held] for an item, once [shownId] is shown: a stream that failed is
 * forgotten when another item is shown, so coming back tries it again; a file that cannot be
 * played here stays so for its item.
 */
fun keptPlayFailure(held: Pair<String, PlayFailure>?, shownId: String?): Pair<String, PlayFailure>? =
    if (held != null && held.second == PlayFailure.Stream && held.first != shownId) null else held

/**
 * The page for [state]. [imageFailed] is what Coil reported for the current item's file: a
 * decode failure is the page that names the format, a fetch failure the failed page with
 * Try again. [playFailed] is what the player reported for a video or a sound ([failureOf]).
 */
fun viewerPage(state: ViewerState, imageFailed: ImageFailure?, playFailed: PlayFailure? = null): ViewerPage {
    when (val status = state.status) {
        is ViewerStatus.Gone, is ViewerStatus.Trashed -> return ViewerPage.Gone(state.hasNext)
        is ViewerStatus.Failed -> return ViewerPage.Failed(reasonOf(status.reason), status.canRetry)
        else -> Unit
    }
    val item = state.item ?: return ViewerPage.Waiting
    return when (item.kind) {
        ItemKind.VIDEO, ItemKind.AUDIO -> {
            val file = item.file ?: return ViewerPage.Waiting
            val video = item.kind == ItemKind.VIDEO
            when (playFailed) {
                is PlayFailure.CannotPlay -> ViewerPage.CannotPlay(video, playFailed.format)
                is PlayFailure.CannotDecode -> ViewerPage.CannotPlay(video, playFailed.format, decodingFailed = true)
                PlayFailure.Stream -> ViewerPage.Failed(GridReason.NoAnswer, true)
                PlayFailure.NoPicture -> if (video) ViewerPage.SoundOfVideo(file) else ViewerPage.Sound(file, item.cover)
                null -> if (video) ViewerPage.Video(file) else ViewerPage.Sound(file, item.cover)
            }
        }
        // Not media: the library takes none, so one that appears is shown as a file that cannot be.
        ItemKind.OTHER -> item.file?.let { ViewerPage.CannotDecode(it.typeName) } ?: ViewerPage.Waiting
        ItemKind.IMAGE, ItemKind.ANIMATION -> {
            val file = item.file ?: return ViewerPage.Waiting
            when (imageFailed) {
                ImageFailure.Decode -> ViewerPage.CannotDecode(file.typeName)
                ImageFailure.Fetch -> ViewerPage.Failed(GridReason.NoAnswer, true)
                null -> ViewerPage.Picture(file, item.kind == ItemKind.ANIMATION)
            }
        }
    }
}

/**
 * How many pages the pager has: the grid's item count, else as far as is known, the current
 * item and one after it when there is one.
 */
fun pageCount(state: ViewerState): Int {
    // An empty grid is one page, the gone page.
    state.count?.let { return it.coerceIn(1uL, Int.MAX_VALUE.toULong()).toInt() }
    val position = state.position?.toLong() ?: 0L
    return (position + 1 + if (state.hasNext) 1 else 0).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
}

/**
 * The grid's tile, in its one space, for [page] when it is not the current one: shown enlarged
 * while it is dragged in. Null while the tile of the current item is not known.
 */
fun neighbourTile(state: ViewerState, page: Int): Long? {
    val tile = state.tile ?: return null
    val position = state.position ?: return null
    return tile.toLong() - position.toLong() + page
}

/** What Coil reported for an item's file, and the request that failed. */
private data class FailedPicture(val itemId: String, val ask: Ask, val failed: ImageFailure)

/** What the viewer draws. */
data class ViewerView(
    val state: ViewerState,
    val page: ViewerPage,
    val title: String,
    /** How many times Try again was asked: a picture is asked for again at each. */
    val attempt: Int,
    /** How often a file was given without the token until now ([Ask.tokenless]). */
    val tokenless: Int = 0,
)

/** The viewer over a grid, at one of its items, over the core's `ItemViewer`. */
class ViewerLogic private constructor(private val viewer: ItemViewer) {
    companion object {
        /**
         * Opens the viewer over [grid] at [position] among its items. With [children], the grid's
         * folder tiles counted, it opens at that item's tile, its thumbnail at once; without (a
         * viewer restored before its grid has been read), at the first item and then at
         * [position]. Null once the grid is closed.
         */
        fun open(grid: GridLogic, position: Long, children: Long?): ViewerLogic? {
            val viewer = if (children != null) {
                grid.open(children + position)
            } else {
                grid.open(0)?.also { if (position > 0) it.go(position.toULong()) }
            }
            return viewer?.let(::ViewerLogic)
        }
    }

    @Volatile
    private var closed = false

    /** Whether [close] has run. */
    val isClosed: Boolean get() = closed
    private val closedSignal = CompletableDeferred<Unit>()

    /** The current item's id, with what Coil reported for its file. */
    private val failure = MutableStateFlow<FailedPicture?>(null)

    /** The current item's id, with what the player reported for its file. */
    private val playFailure = MutableStateFlow<Pair<String, PlayFailure>?>(null)
    private val attempts = MutableStateFlow(0)

    /** How often the current item's file was given without the token ([Ask.tokenless]). */
    private var tokenless = 0
    private var hadToken = false

    /** The core's state now; null once closed. */
    fun state(): ViewerState? = if (closed) null else viewer.state()

    /** What to draw, from now on; it ends when the viewer is closed. */
    fun views(): Flow<ViewerView> = merge<Any>(
        combine(viewer.states().catch { if (!closed) throw it }, failure, playFailure, attempts) { state, failed, played, attempt ->
            val request = state.item?.file?.request?.asked()
            if (request != null) {
                if (hadToken && !request.authorized) tokenless++
                hadToken = request.authorized
            }
            // A file that did not come is forgotten once the core gives another request for it,
            // which a new address or a new header is: it is asked for again. And any failure is
            // once the core has given the file without the token since its picture was made,
            // though the same request came back with nothing drawn in between.
            val again = failed?.takeIf {
                it.itemId == state.item?.id &&
                    (it.ask.tokenless != tokenless || it.failed == ImageFailure.Fetch && it.ask.asked != request)
            }
            if (again != null) failure.compareAndSet(again, null)
            val mine = failed?.takeIf { it !== again && it.itemId == state.item?.id }?.failed
            val kept = keptPlayFailure(played, state.item?.id)
            if (kept !== played) playFailure.compareAndSet(played, kept)
            val playMine = kept?.takeIf { it.first == state.item?.id }?.second
            ViewerView(state, viewerPage(state, mine, playMine), viewerTitle(state.item), attempt, tokenless)
        },
        flow {
            closedSignal.await()
            emit(Closed)
        },
    ).transformWhile { event ->
        if (event === Closed || closed) {
            false
        } else {
            emit(event as ViewerView)
            true
        }
    }

    private object Closed

    fun next() {
        if (!closed) viewer.next()
    }

    fun previous() {
        if (!closed) viewer.previous()
    }

    /** Moves to the item at [position] among the grid's items: the pager's settled page. */
    fun go(position: Long) {
        if (closed || position < 0) return
        if (viewer.state().position?.toLong() == position) return
        viewer.go(position.toULong())
    }

    /** Coil could not show the file of the item [itemId], sent as [ask] has it. */
    fun imageFailed(itemId: String, ask: Ask, failed: ImageFailure) {
        // Without the token nothing was asked of the library: nothing is concluded.
        if (!ask.asked.authorized) return
        failure.value = FailedPicture(itemId, ask, failed)
    }

    /** The player could not play the file of the item [itemId] as it is ([failureOf]). */
    fun playFailed(itemId: String, failed: PlayFailure) {
        playFailure.value = itemId to failed
    }

    /** Try again: the core reads what failed again, and the picture or the stream is asked for again. */
    fun retry() {
        if (closed) return
        failure.value = null
        playFailure.value = null
        attempts.value++
        viewer.retry()
    }

    /** Drops the viewer: nothing it started reads any more. The grid stays open. */
    fun close() {
        if (closed) return
        closed = true
        closedSignal.complete(Unit)
        viewer.close()
    }
}
